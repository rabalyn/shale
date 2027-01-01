//! Drawings stored in the open Excalidraw scene format (`.excalidraw` JSON files),
//! with a small hand-drawn style canvas editor.

use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Shape, Stroke, Ui, Vec2};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::diagram_canvas::layout::{anchor_point, anchor_ratios};
use crate::diagram_canvas::{
    blocker, canvas_background, curve, fit_rect, head_reach, hit_outline, hit_path, link_mark_rect, paint_grid, paint_head, paint_link_mark, panel_frame, path_midpoint, rotate_about, stroke_reach, stroke_shapes, with_opacity, History,
};
use crate::diagram_canvas::{bounded, keep_move, keep_point, takes_dashes, within_reach};
pub use crate::diagram_canvas::{dark_variant, parse_color, View};
#[cfg(test)]
use crate::diagram_canvas::{HEADS, STROKE_STYLES};
use crate::draw_editor::{Change, Drag, Editor, Style, Tool};
#[cfg(test)]
use crate::draw_editor::{BG_COLORS, STROKE_COLORS};

mod arrange;
// the devices, ports and cables of a drawing, and where the labels of shapes are stored (SHAPE-051, SHAPE-065)
pub(crate) mod board;
mod cable_colours;
#[cfg(test)]
pub(crate) use cable_colours::hues_tests::two_kinds;
pub(crate) mod canvas;
pub(crate) mod canvas_rewrite;
mod clip;
mod connect;
mod connect_to;
mod copies;
mod device_snap;
mod document;
mod elbow;
#[cfg(test)]
mod elbow_repro_tests;
#[cfg(test)]
mod elbow_tests;
mod far;
mod follow;
#[cfg(test)]
mod group_tests;
mod groups;
mod highlight;
#[cfg(test)]
pub(crate) mod keep_tests;
mod numbers;
#[cfg(test)]
mod reach_tests;
mod resize;
mod ring;
use connect::*;
use text_box::{close_box, measure_box, BoxEdit};
#[cfg(test)]
mod canvas_rewrite_tests;
pub(crate) mod excalidraw_md;
mod line_points;
mod links;
pub(crate) mod pictures;
// shapes of a library in a drawing (SHAPE-015, SHAPE-050 to SHAPE-054): the panel inserts them, arrow ends ask for the devices (DRAW-037)
#[cfg(test)]
mod board_contract_tests;
pub(crate) mod shape_insert;
#[cfg(test)]
mod shape_panel_tests;
#[cfg(test)]
mod shape_tests;
// what only the panel sends to a board (SHAPE-083, SHAPE-091): tests only until it does
#[cfg(test)]
mod shape_set;
mod shape_update;
#[cfg(test)]
mod shape_update_tests;
mod text_box;
#[cfg(test)]
mod ui_tests;
pub(crate) use connect::{container_of, is_closed_line, is_connector};
pub(crate) use groups::groups_of;
pub use links::{element_link, link_lines, rewrite_link_texts, DrawingAction, ElementLink};

/// Excalidraw font id of a text element (1 hand-drawn, 2 normal, 3 code).
pub fn font_family_of_pub(e: &Element) -> u64 {
    font_family_of(e)
}

/// Is this text a label inside a shape?
pub fn is_label_pub(e: &Element) -> bool {
    container_of(e).is_some()
}

/// Text alignment: 0 left, 1 centre, 2 right.
pub fn text_align_pub(e: &Element) -> u8 {
    match text_align_of(e) {
        egui::Align::Center => 1,
        egui::Align::Max => 2,
        _ => 0,
    }
}

/// A small scene for the tests: a rectangle labelled "Idea", an arrow and a text.
#[cfg(test)]
pub const SAMPLE_SCENE: &str = r##"{
  "type": "excalidraw",
  "version": 2,
  "source": "shale",
  "elements": [
    {"id":"s1","type":"rectangle","x":40,"y":40,"width":220,"height":110,"angle":0,"strokeColor":"#1971c2","backgroundColor":"#a5d8ff","fillStyle":"hachure","strokeWidth":2,"strokeStyle":"solid","roughness":1,"opacity":100,"seed":11,"version":1,"versionNonce":1,"isDeleted":false,"groupIds":[],"frameId":null,"roundness":{"type":3},"boundElements":[{"id":"s2","type":"text"},{"id":"s3","type":"arrow"}],"updated":1,"link":null,"locked":false},
    {"id":"s2","type":"text","x":78,"y":80,"width":150,"height":30,"angle":0,"strokeColor":"#1e1e1e","backgroundColor":"transparent","fillStyle":"solid","strokeWidth":1,"strokeStyle":"solid","roughness":1,"opacity":100,"seed":12,"version":1,"versionNonce":1,"isDeleted":false,"groupIds":[],"frameId":null,"roundness":null,"boundElements":null,"updated":1,"link":null,"locked":false,"text":"Idea","fontSize":24,"fontFamily":1,"textAlign":"center","verticalAlign":"middle","containerId":"s1","originalText":"Idea","lineHeight":1.25,"autoResize":true},
    {"id":"s3","type":"arrow","x":270,"y":95,"width":140,"height":0,"angle":0,"strokeColor":"#1e1e1e","backgroundColor":"transparent","fillStyle":"solid","strokeWidth":2,"strokeStyle":"solid","roughness":1,"opacity":100,"seed":13,"version":1,"versionNonce":1,"isDeleted":false,"groupIds":[],"frameId":null,"roundness":{"type":2},"boundElements":null,"updated":1,"link":null,"locked":false,"points":[[0,0],[140,0]],"lastCommittedPoint":null,"startBinding":{"elementId":"s1","focus":0,"gap":0,"fixedPoint":[1,0.5]},"endBinding":{"elementId":"s4","focus":0,"gap":0,"fixedPoint":[0,0.5]},"startArrowhead":null,"endArrowhead":"triangle"},
    {"id":"s4","type":"ellipse","x":420,"y":40,"width":170,"height":110,"angle":0,"strokeColor":"#2f9e44","backgroundColor":"#b2f2bb","fillStyle":"cross-hatch","strokeWidth":2,"strokeStyle":"solid","roughness":1,"opacity":100,"seed":14,"version":1,"versionNonce":1,"isDeleted":false,"groupIds":[],"frameId":null,"roundness":{"type":2},"boundElements":[{"id":"s5","type":"text"},{"id":"s3","type":"arrow"}],"updated":1,"link":null,"locked":false},
    {"id":"s5","type":"text","x":462,"y":80,"width":90,"height":30,"angle":0,"strokeColor":"#1e1e1e","backgroundColor":"transparent","fillStyle":"solid","strokeWidth":1,"strokeStyle":"solid","roughness":1,"opacity":100,"seed":15,"version":1,"versionNonce":1,"isDeleted":false,"groupIds":[],"frameId":null,"roundness":null,"boundElements":null,"updated":1,"link":null,"locked":false,"text":"Note","fontSize":24,"fontFamily":1,"textAlign":"center","verticalAlign":"middle","containerId":"s4","originalText":"Note","lineHeight":1.25,"autoResize":true}
  ],
  "appState": {"viewBackgroundColor": "#ffffff", "gridSize": null},
  "files": {}
}"##;

fn d_type() -> String {
    "excalidraw".into()
}
fn d_two() -> u32 {
    2
}
fn d_black() -> String {
    "#1e1e1e".into()
}
fn d_transparent() -> String {
    "transparent".into()
}
fn d_hachure() -> String {
    "hachure".into()
}
fn d_solid() -> String {
    "solid".into()
}
fn d_one() -> f64 {
    1.0
}
fn d_hundred() -> f64 {
    100.0
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Scene {
    #[serde(rename = "type", default = "d_type")]
    pub kind: String,
    #[serde(default = "d_two")]
    pub version: u32,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub elements: Vec<Element>,
    #[serde(rename = "appState", default)]
    pub app_state: Map<String, Value>,
    #[serde(default)]
    pub files: Map<String, Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
    /// Pictures of an Obsidian plugin drawing: (fileId, link target) from its `## Embedded Files`
    /// section. Not part of the scene JSON.
    #[serde(skip)]
    pub embedded: Vec<(String, String)>,
    /// While cables are shown in colours of their own (DRAW-051): the place of each in the palette. Never saved.
    #[serde(skip)]
    pub cable_colours: std::collections::HashMap<String, [[u8; 3]; 2]>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", remote = "Self")]
pub struct Element {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub width: f64,
    #[serde(default)]
    pub height: f64,
    #[serde(default)]
    pub angle: f64,
    #[serde(default = "d_black")]
    pub stroke_color: String,
    #[serde(default = "d_transparent")]
    pub background_color: String,
    #[serde(default = "d_hachure")]
    pub fill_style: String,
    #[serde(default = "d_one")]
    pub stroke_width: f64,
    #[serde(default = "d_solid")]
    pub stroke_style: String,
    #[serde(default = "d_one")]
    pub roughness: f64,
    #[serde(default = "d_hundred")]
    pub opacity: f64,
    #[serde(default)]
    pub seed: u64,
    #[serde(default)]
    pub version: u64,
    #[serde(default)]
    pub version_nonce: u64,
    #[serde(default)]
    pub is_deleted: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f64>,
    /// Every other field (bindings, groups, arrowheads, ...) is kept as-is.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
    /// What stood where a number belongs and is none (a text, `null`): it is written back as it was (`numbers`).
    #[serde(skip)]
    pub unread: Map<String, Value>,
}

impl Default for Scene {
    fn default() -> Self {
        let mut app_state = Map::new();
        app_state.insert("viewBackgroundColor".into(), json!("#ffffff"));
        app_state.insert("gridSize".into(), Value::Null);
        Scene { kind: d_type(), version: 2, source: "shale".into(), elements: vec![], app_state, files: Map::new(), extra: Map::new(), embedded: vec![], cable_colours: Default::default() }
    }
}

impl Scene {
    pub fn parse(s: &str) -> Result<Scene, String> {
        if s.trim().is_empty() {
            return Ok(Scene::default());
        }
        serde_json::from_str(s).map_err(|e| e.to_string())
    }
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
    /// The scene of a drawing file's text: `.excalidraw` JSON, a `.excalidraw.md` file of the
    /// Obsidian Excalidraw plugin, or an Obsidian `.canvas`.
    pub fn from_file_text(path: &Path, text: &str) -> Result<Scene, String> {
        if crate::drawing::excalidraw_md::is_plugin_file(path) {
            crate::drawing::excalidraw_md::read(text)
        } else if crate::drawing::canvas::is_canvas_path(path) {
            crate::drawing::canvas::to_scene(text)
        } else {
            Scene::parse(text)
        }
    }
    /// Read a drawing file (any of the two formats).
    pub fn read_file(abs: &Path) -> Result<Scene, String> {
        let text = crate::fsutil::read_to_string(abs).map_err(|e| e.to_string())?;
        Scene::from_file_text(abs, &text)
    }
    pub fn live(&self) -> impl Iterator<Item = &Element> {
        self.elements.iter().filter(|e| !e.is_deleted)
    }
    /// The visible elements that the canvas can show: those within its reach (DRAW-047). Only these are painted, hit, selected and
    /// arranged; the others stay in the file as they are.
    pub fn shown(&self) -> impl Iterator<Item = &Element> {
        self.live().filter(|e| e.in_reach())
    }
    /// The box of what is shown: the visible elements with a little room around them. The PDF export fits or splits this
    /// box, and the paper of the canvas is measured against it (DRAW-064).
    pub fn shown_box(&self) -> Option<Rect> {
        self.bounds().map(|b| b.expand(20.0))
    }
    /// World bounds of all visible elements.
    pub fn bounds(&self) -> Option<Rect> {
        let mut r: Option<Rect> = None;
        for e in self.shown() {
            let b = e.bounds();
            r = Some(match r {
                Some(x) => x.union(b),
                None => b,
            });
        }
        r
    }
}

impl Element {
    /// Whether every place of this element lies where the canvas can draw it (DRAW-047).
    pub fn in_reach(&self) -> bool {
        let (x, y) = (self.x, self.y);
        if !self.is_linear() {
            return [x, y, x + self.width, y + self.height, self.angle].into_iter().all(within_reach);
        }
        // a line is where its points are: they may lie to either side of its start, and farther from it than the reach
        [x, y, self.angle].into_iter().all(within_reach) && self.points.iter().all(|p| within_reach(x + p[0]) && within_reach(y + p[1]))
    }
    /// The line width as it is drawn and hit.
    pub fn line_width(&self) -> f32 {
        bounded(self.stroke_width, 1000.0)
    }
    /// The letter size of a text as it is drawn.
    pub fn letter_size(&self) -> f32 {
        bounded(self.font_size.unwrap_or(20.0), 1000.0)
    }
    pub fn is_linear(&self) -> bool {
        matches!(self.kind.as_str(), "line" | "arrow" | "freedraw")
    }
    /// The box of the element as it is drawn, before it is turned: of a curved line the box of its curve.
    pub fn bounds(&self) -> Rect {
        if self.points.len() > 2 && is_curved(self) {
            return curve::extent(&self.points.iter().map(|p| Pos2::new((self.x + p[0]) as f32, (self.y + p[1]) as f32)).collect::<Vec<_>>());
        }
        self.points_box()
    }
    /// The box of the points of a line, else of the element: what `width` and `height` of a file are.
    pub fn points_box(&self) -> Rect {
        if self.is_linear() && !self.points.is_empty() {
            let mut r = Rect::NOTHING;
            for p in &self.points {
                r.extend_with(Pos2::new((self.x + p[0]) as f32, (self.y + p[1]) as f32));
            }
            return r;
        }
        Rect::from_min_size(Pos2::new(self.x as f32, self.y as f32), Vec2::new(self.width as f32, self.height as f32))
    }
    fn arrowhead(&self, key: &str) -> Option<String> {
        self.extra.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
    }
    fn has_roundness(&self) -> bool {
        self.extra.get("roundness").map(|v| !v.is_null()).unwrap_or(false)
    }
    fn touch(&mut self, rng: &mut Rng) {
        self.version += 1;
        self.version_nonce = rng.next() % 2_000_000_000;
        self.extra.insert("updated".into(), json!(now_ms()));
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Tiny deterministic random generator (xorshift).
#[derive(Clone)]
pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) | 1)
    }
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    /// -1.0 ..= 1.0
    pub fn f(&mut self) -> f32 {
        (self.next() % 20001) as f32 / 10000.0 - 1.0
    }
}

pub fn new_id(rng: &mut Rng) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-";
    (0..20).map(|_| A[(rng.next() % A.len() as u64) as usize] as char).collect()
}

// ---------------------------------------------------------------------------------------------
// Rendering

/// Outline of a closed shape in world coordinates.
fn outline(e: &Element) -> Vec<Pos2> {
    let x = e.x as f32;
    let y = e.y as f32;
    let w = e.width as f32;
    let h = e.height as f32;
    let c = Pos2::new(x + w / 2.0, y + h / 2.0);
    let pts: Vec<Pos2> = match e.kind.as_str() {
        "rectangle" => {
            if e.has_roundness() {
                let r = (w.abs().min(h.abs()) * 0.25).min(32.0);
                let mut v = Vec::new();
                let corners = [(x + w - r, y + r, -90.0f32), (x + w - r, y + h - r, 0.0), (x + r, y + h - r, 90.0), (x + r, y + r, 180.0)];
                for (cx, cy, start) in corners {
                    for i in 0..=6 {
                        let a = (start + i as f32 * 15.0).to_radians();
                        v.push(Pos2::new(cx + r * a.cos(), cy + r * a.sin()));
                    }
                }
                v
            } else {
                vec![Pos2::new(x, y), Pos2::new(x + w, y), Pos2::new(x + w, y + h), Pos2::new(x, y + h)]
            }
        }
        "diamond" => vec![Pos2::new(c.x, y), Pos2::new(x + w, c.y), Pos2::new(c.x, y + h), Pos2::new(x, c.y)],
        "ellipse" => (0..48)
            .map(|i| {
                let a = i as f32 / 48.0 * std::f32::consts::TAU;
                Pos2::new(c.x + w / 2.0 * a.cos(), c.y + h / 2.0 * a.sin())
            })
            .collect(),
        _ => vec![],
    };
    pts.into_iter().map(|p| rotate_about(p, c, e.angle as f32)).collect()
}

/// The places an element is painted through, for what needs to know where it is on paper (DRAW-075): a line, arrow or stroke its
/// path, a shape its outline turned as it is, anything else the corners of its box, which is painted unturned.
pub(crate) fn painted_path(e: &Element) -> Vec<Pos2> {
    match e.kind.as_str() {
        "rectangle" | "diamond" | "ellipse" => outline(e),
        "line" | "arrow" | "freedraw" => linear_points(e),
        _ => {
            let b = e.bounds();
            vec![b.min, b.max]
        }
    }
}

/// How round the corners of an elbow arrow are.
const ELBOW_RADIUS: f32 = 16.0;

/// Whether a line or arrow is drawn as a smooth curve through its points (DRAW-065).
pub(crate) fn is_curved(e: &Element) -> bool {
    matches!(e.kind.as_str(), "line" | "arrow") && e.has_roundness() && !elbow::is_elbow(e)
}

/// The path that is drawn through these points of the line or scribble `e`.
fn path_of(e: &Element, points: Vec<Pos2>) -> Vec<Pos2> {
    if is_curved(e) {
        curve::smooth(&points)
    } else if elbow::is_elbow(e) {
        curve::rounded(&points, ELBOW_RADIUS)
    } else {
        points
    }
}

/// The path a line or scribble is drawn and hit along.
fn linear_points(e: &Element) -> Vec<Pos2> {
    path_of(e, turned_points(e))
}

/// The points of a line or scribble, turned as it is.
fn turned_points(e: &Element) -> Vec<Pos2> {
    let c = e.bounds().center();
    e.points.iter().map(|p| rotate_about(Pos2::new((e.x + p[0]) as f32, (e.y + p[1]) as f32), c, e.angle as f32)).collect()
}

/// Hand-drawn wobble: subdivide and jitter points (deterministic per seed).
fn roughen(pts: &[Pos2], closed: bool, amount: f32, rng: &mut Rng) -> Vec<Pos2> {
    if amount <= 0.0 || pts.len() < 2 {
        let mut v = pts.to_vec();
        if closed && !v.is_empty() {
            v.push(v[0]);
        }
        return v;
    }
    let mut out = Vec::new();
    let n = pts.len();
    let segs = if closed { n } else { n - 1 };
    for i in 0..segs {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let len = (b - a).length();
        let steps = ((len / 40.0).ceil() as usize).clamp(1, 12);
        let normal = if len > 0.0 { Vec2::new(-(b - a).y, (b - a).x) / len } else { Vec2::ZERO };
        for s in 0..steps {
            let t = s as f32 / steps as f32;
            let jitter = if s == 0 { 0.6 } else { 1.0 };
            let p = a + (b - a) * t + normal * rng.f() * amount * jitter + Vec2::new(rng.f(), rng.f()) * amount * 0.3;
            out.push(p);
        }
    }
    let last = if closed { pts[0] } else { pts[n - 1] };
    out.push(last + Vec2::new(rng.f(), rng.f()) * amount * 0.5);
    out
}

/// The wobble of a curve: its points are moved, not the steps it is drawn with.
fn shaken(points: &[Pos2], amount: f32, rng: &mut Rng) -> Vec<Pos2> {
    points.iter().map(|p| *p + Vec2::new(rng.f(), rng.f()) * amount * 0.5).collect()
}

/// How far the hand-drawn wobble of an element moves what is painted, as the amount given to `roughen` and `shaken`.
fn wobble(e: &Element) -> f32 {
    bounded(e.roughness, 100.0) * 1.4
}

/// Lines and arrows wobble less than shapes.
const LINE_WOBBLE: f32 = 0.8;
/// How far from its place a wobbled point can be painted, as a multiple of the amount: `roughen` moves one by at most
/// 1 + 0.3 * sqrt 2 = 1.43. `shaken` moves the points by 0.71 and the curve through them by at most 4/3 of that (the weights
/// of its control points), a rounded corner by at most twice that.
const WOBBLE_REACH: f32 = 1.5;
/// The width of a stroke of the hand and the radius of a single dot of it, as multiples of the line width.
const PEN_WIDTH: f32 = 1.8;
const DOT_RADIUS: f32 = 1.2;
/// What is painted further than the widths say on paper of any scale, in points: the least stroke of 0.6, the fixed 0.6 of a
/// dot's radius and the 1 wide dashes of a frame.
pub(crate) const LEAST_REACH_PT: f32 = 1.1;

/// How far past `painted_path` the strokes of an element are painted, in units of the drawing (DRAW-075). Heads
/// (`head_boxes`), texts and `LEAST_REACH_PT` are apart; hatching stays inside the outline's reach.
pub(crate) fn painted_margin(e: &Element) -> f32 {
    let width = e.line_width();
    let stroke = stroke_reach(width, &e.stroke_style);
    match e.kind.as_str() {
        "rectangle" | "diamond" | "ellipse" => stroke + WOBBLE_REACH * wobble(e),
        "line" | "arrow" => stroke + WOBBLE_REACH * LINE_WOBBLE * wobble(e),
        "freedraw" if e.points.len() == 1 => width * DOT_RADIUS,
        "freedraw" => width * PEN_WIDTH * 0.5,
        _ => 0.0,
    }
}

/// The heads of the line or arrow `e` with the points `raw`: name, tip and where the line comes from.
fn heads_of<'a>(e: &'a Element, raw: &'a [Pos2]) -> impl Iterator<Item = (String, Pos2, Pos2)> + 'a {
    [("endArrowhead", true), ("startArrowhead", false)].into_iter().filter_map(move |(key, at_end)| {
        let tip = if at_end { raw[raw.len() - 1] } else { raw[0] };
        let from = if is_curved(e) { curve::head_from(raw, at_end) } else { Some(raw[if at_end { raw.len() - 2 } else { 1 }]) };
        Some((e.arrowhead(key)?, tip, from?))
    })
}

/// A box around each head that is painted on `e`.
pub(crate) fn head_boxes(e: &Element) -> Vec<Rect> {
    let raw = turned_points(e);
    if !matches!(e.kind.as_str(), "line" | "arrow") || raw.len() < 2 {
        return Vec::new();
    }
    let around = |(_, tip, from): (String, Pos2, Pos2)| Rect::from_center_size(tip, Vec2::splat(2.0 * head_reach((tip - from).length(), e.line_width())));
    heads_of(e, &raw).map(around).collect()
}

/// Parallel hatch lines inside a polygon (world coords), at `angle` radians, `gap` apart.
fn hatch_lines(poly: &[Pos2], gap: f32, angle: f32) -> Vec<[Pos2; 2]> {
    if poly.len() < 3 || gap <= 0.5 {
        return vec![];
    }
    let (s, c) = angle.sin_cos();
    let rot: Vec<Pos2> = poly.iter().map(|p| Pos2::new(p.x * c + p.y * s, -p.x * s + p.y * c)).collect();
    let min_y = rot.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    let max_y = rot.iter().map(|p| p.y).fold(f32::MIN, f32::max);
    let mut out = Vec::new();
    let mut y = min_y + gap / 2.0;
    let mut guard = 0;
    while y < max_y && guard < 2000 {
        guard += 1;
        let mut xs = Vec::new();
        for i in 0..rot.len() {
            let a = rot[i];
            let b = rot[(i + 1) % rot.len()];
            if (a.y <= y && b.y > y) || (b.y <= y && a.y > y) {
                let t = (y - a.y) / (b.y - a.y);
                xs.push(a.x + (b.x - a.x) * t);
            }
        }
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        for pair in xs.chunks(2) {
            if pair.len() == 2 {
                let un = |x: f32| Pos2::new(x * c - y * s, x * s + y * c);
                out.push([un(pair[0]), un(pair[1])]);
            }
        }
        y += gap;
    }
    out
}

/// Paint all elements. `dark` turns colours into their dark-canvas variants.
pub fn paint_scene(painter: &egui::Painter, scene: &Scene, view: &View, dark: bool, skip_id: Option<&str>, pics: &crate::drawing::pictures::Pictures) {
    paint_seen(painter, scene, view, dark, skip_id, pics, &Default::default());
}

/// [`paint_scene`] of an open drawing, which may show some elements otherwise than the file says (DRAW-057).
fn paint_seen(painter: &egui::Painter, scene: &Scene, view: &View, dark: bool, skip_id: Option<&str>, pics: &crate::drawing::pictures::Pictures, seen: &far::Seen) {
    let mut shapes = Vec::new();
    for e in scene.shown() {
        if Some(e.id.as_str()) == skip_id {
            continue;
        }
        let cable = scene.cable_colours.get(&e.id).copied();
        for e in far::instead(seen, e) {
            paint_element(painter, e, view, dark, pics, cable, &mut shapes);
        }
    }
    painter.extend(shapes);
}

/// The grey dashed outline of what is not painted; a solid one when it is too long for dashes (DRAW-047).
fn dashed_outline(pts: Vec<Pos2>, out: &mut Vec<Shape>) {
    let line = Stroke::new(1.0, Color32::GRAY);
    if takes_dashes(&pts) {
        out.extend(Shape::dashed_line(&pts, line, 6.0, 4.0));
    } else {
        out.push(Shape::line(pts, line));
    }
}

pub(crate) fn paint_element(painter: &egui::Painter, e: &Element, view: &View, dark: bool, pics: &crate::drawing::pictures::Pictures, cable: Option<[[u8; 3]; 2]>, out: &mut Vec<Shape>) {
    let col = |s: &str| parse_color(s).map(|c| if dark { dark_variant(c) } else { c }).map(|c| with_opacity(c, e.opacity));
    let stroke_col = cable_colours::line_colour(e, dark, cable).unwrap_or(Color32::TRANSPARENT);
    let width = (e.line_width() * view.zoom).max(0.6);
    let stroke = Stroke::new(width, stroke_col);
    let mut rng = Rng::new(e.seed.wrapping_add(7));
    let rough = wobble(e);
    let to_s = |pts: Vec<Pos2>| pts.into_iter().map(|p| view.to_screen(p)).collect::<Vec<_>>();
    match e.kind.as_str() {
        "rectangle" | "diamond" | "ellipse" => {
            let poly = outline(e);
            if let Some(bg) = col(&e.background_color) {
                match e.fill_style.as_str() {
                    "solid" => out.push(Shape::convex_polygon(to_s(poly.clone()), bg, Stroke::NONE)),
                    style => {
                        let gap = (e.line_width() * 4.0).max(6.0) + 2.0;
                        let hs = Stroke::new((e.line_width() * 0.6 * view.zoom).max(0.6), bg);
                        let mut lines = hatch_lines(&poly, gap, -0.715);
                        if style == "cross-hatch" {
                            lines.extend(hatch_lines(&poly, gap, 0.855));
                        }
                        for l in lines {
                            let pts = roughen(&l, false, rough * 0.4, &mut rng);
                            out.push(Shape::line(to_s(pts), hs));
                        }
                    }
                }
            }
            let passes = if rough > 0.0 { 2 } else { 1 };
            for _ in 0..passes {
                let pts = roughen(&poly, true, rough, &mut rng);
                stroke_shapes(to_s(pts), stroke, &e.stroke_style, out);
            }
        }
        "line" | "arrow" => {
            let raw = turned_points(e);
            if raw.len() < 2 {
                return;
            }
            let pts = path_of(e, raw.clone());
            let bent = raw.len() > 2 && (is_curved(e) || elbow::is_elbow(e));
            if is_closed_line(e) {
                if let Some(bg) = col(&e.background_color) {
                    crate::diagram::solid_polygon(to_s(pts.clone()), bg, out);
                }
            }
            let passes = if rough > 0.0 { 2 } else { 1 };
            for _ in 0..passes {
                let r = if bent { path_of(e, shaken(&raw, rough * LINE_WOBBLE, &mut rng)) } else { roughen(&pts, false, rough * LINE_WOBBLE, &mut rng) };
                stroke_shapes(to_s(r), stroke, &e.stroke_style, out);
            }
            let solid = Stroke::new(width, stroke_col);
            for (kind, tip, from) in heads_of(e, &raw) {
                paint_head(&kind, tip, from, e.line_width(), solid, view, out);
            }
        }
        "freedraw" => {
            let pts = linear_points(e);
            if pts.len() == 1 {
                out.push(Shape::circle_filled(view.to_screen(pts[0]), width * DOT_RADIUS, stroke_col));
            } else if pts.len() > 1 {
                out.push(Shape::line(to_s(pts), Stroke::new(width * PEN_WIDTH, stroke_col)));
            }
        }
        "text" => {
            let label = container_of(e).is_some();
            let wrap = if label { Some((e.width as f32 + 2.0) * view.zoom) } else { None };
            let job = text_job(e, view.zoom, stroke_col, wrap);
            let galley = painter.fonts_mut(|f| f.layout_job(job));
            let left = view.to_screen(Pos2::new(e.x as f32, e.y as f32));
            let w = e.width as f32 * view.zoom;
            let anchor = match text_align_of(e) {
                egui::Align::Center => left + Vec2::new(w / 2.0, 0.0),
                egui::Align::Max => left + Vec2::new(w, 0.0),
                _ => left,
            };
            if let Some(bg) = col(&e.background_color) {
                let r = galley.rect.translate(anchor.to_vec2()).expand(4.0 * view.zoom);
                out.push(Shape::rect_filled(r, CornerRadius::same(4), bg));
            }
            out.push(Shape::galley(anchor, galley, stroke_col));
        }
        _ => {
            let b = e.bounds();
            let r = Rect::from_min_max(view.to_screen(b.min), view.to_screen(b.max));
            let picture = if e.kind == "image" { e.extra.get("fileId").and_then(|v| v.as_str()).and_then(|id| pics.get(id)) } else { None };
            if let Some(tex) = picture {
                let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                out.push(Shape::image(*tex, r, uv, with_opacity(Color32::WHITE, e.opacity)));
                return;
            }
            // Unknown element types (frames, pictures that can't be shown, ...): a dashed box.
            let pts = vec![r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
            dashed_outline(pts, out);
        }
    }
}

/// Paint a whole scene fitted into `rect` (used for embeds in notes).
pub fn paint_thumbnail(painter: &egui::Painter, scene: &Scene, rect: Rect, dark: bool, pics: &crate::drawing::pictures::Pictures) {
    let Some(b) = scene.bounds() else {
        painter.text(rect.center(), Align2::CENTER_CENTER, "Empty drawing", crate::theme::body_font(), Color32::GRAY);
        return;
    };
    let view = fit_rect(b, rect, 20.0, 1.5);
    paint_scene(&painter.with_clip_rect(rect), scene, &view, dark, None, pics);
}

// ---------------------------------------------------------------------------------------------
// Hit testing

pub fn hit(e: &Element, p: Pos2, tol: f32) -> bool {
    match e.kind.as_str() {
        "rectangle" | "diamond" | "ellipse" => {
            let poly = outline(e);
            hit_outline(p, &poly, tol)
        }
        "line" | "arrow" | "freedraw" => hit_path(p, &linear_points(e), tol, e.line_width()),
        _ => e.bounds().expand(tol * 0.5).contains(p),
    }
}

// ---------------------------------------------------------------------------------------------
// Editor

pub struct DrawingDoc {
    pub rel: PathBuf,
    pub scene: Scene,
    pub error: Option<String>,
    pub dirty: bool,
    pub last_edit: Instant,
    /// What the file held when it was loaded or last saved (DATA-003).
    pub base: crate::vault::Stamp,
    /// Size and modification time of the file when last looked at (DATA-002).
    pub seen: Option<(Option<std::time::SystemTime>, u64)>,
    /// Why the last save failed; the drawing stays dirty (DATA-009).
    pub save_error: Option<String>,
    /// How long the next try of the autosave waits after a failed save (PERF-025).
    pub retry: crate::scheduler::Retry,
    history: History<Vec<Element>>,
    /// where the bound ends of lines and arrows stood on their shapes (DRAW-003)
    follow: follow::Followed,
    /// another number after every write of the scene, and another one for every open file (SHAPE-099)
    revision: u64,
    /// the board of this state of the scene, read once for all who ask; empty until then
    reading: std::cell::OnceCell<document::Known>,
    /// what of the reading snapping asks on every frame (DRAW-037); it holds while only lines and arrows change
    devices: std::cell::OnceCell<device_snap::DeviceParts>,
    /// how often the board was read
    #[cfg(test)]
    reads: std::cell::Cell<usize>,
    /// the view, the tool, the selection and what the pointer and the keys are doing (DRAW-029)
    pub ed: Editor,
    /// whether every cable is shown in a colour of its own (DRAW-051)
    cables: cable_colours::Switch,
    /// what the far view and the tints of the signal way show otherwise (DRAW-057)
    far: far::Far,
    /// the elements a resize began with
    held: Vec<Element>,
    /// the ids of the picture entries a paste added to `files`; one that no element names any more (an undo) is not written (DRAW-043)
    pasted_pictures: std::collections::HashSet<String>,
    /// what of `held` keeps its form
    kept_form: resize::KeptForm,
    /// what of the selection the gesture that goes on leaves where it is (DRAW-055)
    still: Vec<String>,
    /// the eraser has its undo step still to take, and has not yet said that a device is one piece
    erasing: (bool, bool),
    /// the group a double-click has gone into (DRAW-024); never saved
    entered: Option<String>,
    /// the selection and the entered group as they were before the last single click (DRAW-042)
    kept: Option<(Vec<String>, Option<String>)>,
    /// what the open text box started with and what the last frame saw of it (DATA-031)
    box_edit: BoxEdit,
    rng: Rng,
    remeasure_free_text: bool,
    /// for an Obsidian `.excalidraw.md` drawing: the file as read (its layout is kept on save)
    plugin_file: Option<String>,
    /// the first frame (which tidies bindings without counting as an edit) is done
    settled: bool,
    /// a read-only canvas has been given what it shows of the vault (EDIT-184, `canvas::decorate`)
    decorated: bool,
    /// shown but never edited or written (an Obsidian canvas); the reason is shown on screen
    pub read_only: Option<String>,
}

/// The next stamp of any drawing.
fn next_revision() -> u64 {
    static REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl DrawingDoc {
    /// `text` is the file's content (`.excalidraw` JSON or an Obsidian `.excalidraw.md` file).
    pub fn new(rel: PathBuf, text: &str) -> DrawingDoc {
        let (scene, error) = match Scene::from_file_text(&rel, text) {
            Ok(s) => (s, None),
            Err(e) => (Scene::default(), Some(format!("Could not read this drawing: {e}"))),
        };
        let plugin_file = crate::drawing::excalidraw_md::is_plugin_file(&rel).then(|| text.to_string());
        let read_only = crate::drawing::canvas::is_canvas_path(&rel).then(|| "Obsidian canvas · read-only".to_string());
        DrawingDoc {
            read_only,
            ed: Editor::new(egui::Id::unique("draw-text")),
            held: vec![],
            pasted_pictures: Default::default(),
            kept_form: Default::default(),
            still: vec![],
            erasing: (false, false),
            cables: Default::default(),
            far: Default::default(),
            plugin_file,
            settled: false,
            decorated: false,
            rel,
            scene,
            error,
            dirty: false,
            last_edit: crate::scheduler::now(),
            base: crate::vault::Stamp::of(text),
            seen: None,
            save_error: None,
            retry: Default::default(),
            history: History::default(),
            follow: Default::default(),
            revision: next_revision(),
            reading: Default::default(),
            devices: Default::default(),
            #[cfg(test)]
            reads: Default::default(),
            entered: None,
            kept: None,
            box_edit: BoxEdit::default(),
            rng: Rng::new(now_ms()),
            remeasure_free_text: false,
        }
    }

    fn snapshot(&mut self) {
        self.history.snapshot(self.scene.elements.clone());
        self.follow.capture(&self.scene);
        self.forget_reading();
    }

    /// The elements are others now (undo, redo): nothing is moved until it is seen again.
    fn forget_places(&mut self) {
        self.follow.clear();
        self.forget_reading();
    }

    /// The elements are about to be others, or are: nothing read of them is used again.
    fn forget_reading(&mut self) {
        self.reading.take();
        self.devices.take();
    }

    /// The scene was written: another stamp, and the board is read anew when it is asked for.
    fn scene_written(&mut self) {
        self.revision = next_revision();
        self.reading.take();
    }

    /// A file that could not be read: shown with the reason, never written.
    pub fn unreadable(rel: PathBuf, why: &str) -> DrawingDoc {
        let mut d = DrawingDoc::new(rel, "");
        d.error = Some(format!("Could not read this drawing: {why}"));
        d
    }

    /// What to write to the file: JSON, or the Obsidian plugin's markdown layout. The text of an open text box is in it (DATA-031).
    pub fn file_text(&self) -> Result<String, String> {
        if self.error.is_some() {
            return Err("the drawing could not be read, so it is not written".into());
        }
        if self.read_only.is_some() {
            return Err("an Obsidian canvas is shown read-only and never written".into());
        }
        let scene = self.without_unused_pastes(self.scene_as_closed());
        self.written(&scene)
    }

    /// [`Self::file_text`] for a search of what the drawing names: the plugin's layout may hold the scene compressed, so it stands beside it as it is.
    pub fn text_to_search(&self) -> Result<String, String> {
        let text = self.file_text()?;
        Ok(if self.plugin_file.is_some() { format!("{text}\n{}", self.scene.to_json()) } else { text })
    }

    /// [`Self::file_text`] for a write: a change that a held key is making is finished first (DRAW-070).
    pub fn text_to_save(&mut self) -> Result<String, String> {
        crate::draw_editor::end_keys_gesture(self);
        self.file_text()
    }

    /// `scene` in the format of this file.
    fn written(&self, scene: &Scene) -> Result<String, String> {
        match &self.plugin_file {
            Some(original) => crate::drawing::excalidraw_md::write(original, scene),
            None => Ok(scene.to_json()),
        }
    }

    /// Point the pictures in `done` (target as written → copy in the vault) at their copies in the
    /// `## Embedded Files` of the plugin file (MEDIA-031); the file is saved afterwards. False when no
    /// entry matches (a drawing of another format has no entries).
    pub fn relink_pictures(&mut self, done: &[(String, PathBuf)]) -> bool {
        let Some(text) = self.plugin_file.as_deref().and_then(|t| crate::drawing::pictures::relink_embedded(t, done)) else { return false };
        self.scene.embedded = crate::drawing::pictures::embedded_files(&text);
        self.plugin_file = Some(text);
        self.changed();
        true
    }

    /// A gesture that changes the scene is going on (a shape being made, moved, resized, by pointer or a held key, an end of a line dragged, the eraser): the limit of the
    /// autosave waits for its end (DATA-001). Panning and a marquee change nothing and do not count.
    pub fn gesture_running(&self) -> bool {
        self.ed.nudging() || matches!(self.ed.drag, Drag::Create { .. } | Drag::Move { .. } | Drag::Resize { .. } | Drag::ResizeMany { .. } | Drag::Endpoint { .. } | Drag::Point(_) | Drag::Erase)
    }

    /// A test sets the gesture that goes on: a move of the selection, or a pan (`None`: it ends).
    #[cfg(test)]
    pub(crate) fn set_test_gesture(&mut self, gesture: Option<bool>) {
        self.ed.drag = match gesture {
            Some(true) => Drag::Pan,
            Some(false) => Drag::Move(crate::draw_editor::Moving::nothing()),
            None => Drag::None,
        };
    }

    fn changed(&mut self) {
        self.devices.take();
        self.lines_changed();
    }

    /// A change of lines and arrows alone, as on every frame of a dragged end: what is read of the devices still holds.
    fn lines_changed(&mut self) {
        self.dirty = true;
        self.last_edit = crate::scheduler::now();
        self.scene_written();
    }

    pub fn undo(&mut self) {
        self.put_typed_text_in_scene(); // so that a redo brings it back
        if self.history.undo(&mut self.scene.elements) {
            self.forget_places();
            self.drop_box();
            self.ed.selection.clear();
            self.changed();
        }
    }

    pub fn redo(&mut self) {
        if self.history.redo(&mut self.scene.elements) {
            self.forget_places();
            self.drop_box();
            self.ed.selection.clear();
            self.changed();
        }
    }

    fn touch_ids(&mut self, ids: &[String]) {
        let mut rng = self.rng.clone();
        for e in self.scene.elements.iter_mut().filter(|e| ids.contains(&e.id)) {
            e.touch(&mut rng);
        }
        self.rng = rng;
    }

    pub fn new_element(&mut self, kind: &str, p: Pos2) -> Element {
        let mut extra = Map::new();
        extra.insert("groupIds".into(), json!([]));
        extra.insert("frameId".into(), Value::Null);
        extra.insert(
            "roundness".into(),
            match kind {
                "rectangle" | "diamond" if self.ed.style.round => json!({"type": 3}),
                "rectangle" | "diamond" => Value::Null,
                "arrow" | "line" | "ellipse" => json!({"type": 2}),
                _ => Value::Null,
            },
        );
        extra.insert("boundElements".into(), Value::Null);
        extra.insert("updated".into(), json!(now_ms()));
        extra.insert("link".into(), Value::Null);
        extra.insert("locked".into(), json!(false));
        let s = self.ed.style.clone();
        let mut e = Element {
            id: new_id(&mut self.rng),
            kind: kind.into(),
            x: p.x as f64,
            y: p.y as f64,
            width: 0.0,
            height: 0.0,
            angle: 0.0,
            stroke_color: s.stroke.clone(),
            background_color: if matches!(kind, "rectangle" | "diamond" | "ellipse") { s.background.clone() } else { "transparent".into() },
            fill_style: s.fill.clone(),
            stroke_width: s.width,
            stroke_style: s.stroke_style.clone(),
            roughness: s.roughness,
            opacity: s.opacity,
            seed: self.rng.next() % 2_000_000_000,
            version: 1,
            version_nonce: self.rng.next() % 2_000_000_000,
            is_deleted: false,
            points: vec![],
            text: None,
            font_size: None,
            extra,
            unread: Map::new(),
        };
        match kind {
            "line" | "arrow" => {
                e.points = vec![[0.0, 0.0], [0.0, 0.0]];
                e.extra.insert("lastCommittedPoint".into(), Value::Null);
                e.extra.insert("startBinding".into(), Value::Null);
                e.extra.insert("endBinding".into(), Value::Null);
                e.extra.insert("startArrowhead".into(), s.start_head.clone().filter(|_| kind == "arrow").map(Value::from).unwrap_or(Value::Null));
                e.extra.insert("endArrowhead".into(), if kind == "arrow" { s.end_head.clone().map(Value::from).unwrap_or(Value::Null) } else { Value::Null });
            }
            "freedraw" => {
                e.points = vec![[0.0, 0.0]];
                e.extra.insert("pressures".into(), json!([]));
                e.extra.insert("simulatePressure".into(), json!(true));
                e.extra.insert("lastCommittedPoint".into(), Value::Null);
            }
            "text" => {
                e.text = Some(String::new());
                e.font_size = Some(s.font_size);
                e.stroke_color = s.text_color.clone();
                e.extra.insert("fontFamily".into(), json!(s.font_family));
                e.extra.insert("textAlign".into(), json!("left"));
                e.extra.insert("verticalAlign".into(), json!("top"));
                e.extra.insert("containerId".into(), Value::Null);
                e.extra.insert("originalText".into(), json!(""));
                e.extra.insert("lineHeight".into(), json!(1.25));
                e.extra.insert("autoResize".into(), json!(true));
            }
            _ => {}
        }
        e
    }

    fn topmost_hit(&self, p: Pos2, tol: f32) -> Option<String> {
        let live: Vec<&Element> = self.scene.shown().collect();
        live.into_iter().rev().filter(|e| !(e.kind == "text" && container_of(e).is_some())).find(|e| hit(e, p, tol)).map(|e| e.id.clone())
    }

    fn selection_bounds(&self) -> Option<Rect> {
        let mut r: Option<Rect> = None;
        for e in self.scene.shown().filter(|e| self.ed.selection.contains(&e.id)) {
            let b = e.bounds();
            r = Some(r.map(|x| x.union(b)).unwrap_or(b));
        }
        r
    }

    fn delete_selection(&mut self) {
        let mut sel = self.free_or_say(&self.ed.selection.clone());
        if sel.is_empty() {
            return;
        }
        self.snapshot();
        self.ed.selection.retain(|id| !sel.contains(id));
        let labels: Vec<String> = self.scene.live().filter(|e| container_of(e).map(|c| sel.contains(&c)).unwrap_or(false)).map(|e| e.id.clone()).collect();
        sel.extend(labels);
        for e in self.scene.elements.iter_mut().filter(|e| sel.contains(&e.id)) {
            e.is_deleted = true;
        }
        let unbound = self.unbind_deleted(&sel);
        sel.extend(unbound);
        self.touch_ids(&sel);
        self.changed();
    }

    fn reorder_selection(&mut self, to_front: bool) {
        let mut sel_ids = self.free_or_say(&self.ed.selection.clone());
        if sel_ids.is_empty() {
            return;
        }
        self.snapshot();
        let labels: Vec<String> = self.scene.elements.iter().filter(|e| container_of(e).map(|c| sel_ids.contains(&c)).unwrap_or(false)).map(|e| e.id.clone()).collect();
        sel_ids.extend(labels);
        let (sel, rest): (Vec<Element>, Vec<Element>) = self.scene.elements.drain(..).partition(|e| sel_ids.contains(&e.id));
        self.scene.elements = if to_front { rest.into_iter().chain(sel).collect() } else { sel.into_iter().chain(rest).collect() };
        self.changed();
    }

    fn commit_text(&mut self, ui: &Ui) {
        let Some(id) = self.ed.editing_text.take() else { return };
        let text = std::mem::take(&mut self.ed.text_buf);
        let edit = std::mem::take(&mut self.box_edit);
        if text_box::never_typed(&text, &edit) {
            self.forget_box(&id, &edit);
            return;
        }
        if self.keeps_words(&id, &text, &edit) {
            self.say_fixed();
            self.history.forget_if_unchanged(&self.scene.elements);
            // (what was typed may have been saved meanwhile, so the drawing stays marked for saving)
            return;
        }
        // a box that was opened and not changed changes nothing (DATA-031)
        if text == edit.base && !text.trim().is_empty() {
            return;
        }
        if let Some(size) = measure_box(ui.ctx(), &self.scene.elements, &id, &text) {
            close_box(&mut self.scene.elements, &id, &text, size);
        }
        self.touch_ids(&[id]);
        self.changed();
    }

    /// Draw the view into `ui`: the editor, or the read-only view. `dark` = dark canvas; `vault`
    /// is used for link colours and the `[[` / `[!` helpers.
    /// The setting for files from outside the vault (MEDIA-019), for `[!` in the text of a drawing.
    pub fn set_outside_files(&mut self, outside: crate::media::intake::OutsideFiles) {
        self.ed.assist.outside = outside;
    }

    pub fn ui(&mut self, ui: &mut Ui, dark: bool, vault: &crate::vault::Vault) -> Option<DrawingAction> {
        if let Some(err) = &self.error {
            ui.colored_label(Color32::from_rgb(255, 120, 120), err);
            ui.label("The file was not changed. Fix or delete it to draw here.");
            return None;
        }
        if self.read_only.is_some() {
            return self.ui_read_only(ui, dark, vault);
        }
        crate::draw_editor::show(self, ui, dark, vault)
    }

    fn start_text(&mut self, wp: Pos2, existing: Option<String>) {
        let wp = keep_point(wp);
        self.snapshot();
        if let Some(id) = existing {
            self.ed.text_buf = self.scene.elements.iter().find(|e| e.id == id).and_then(|e| e.text.clone()).unwrap_or_default();
            self.open_box(id.clone());
            self.ed.selection = vec![id];
        } else {
            let fs = self.ed.style.font_size;
            let mut e = self.new_element("text", wp - Vec2::new(0.0, fs as f32 * 0.6));
            e.width = 10.0;
            e.height = fs * 1.25;
            let id = e.id.clone();
            self.scene.elements.push(e);
            self.scene_written();
            self.ed.text_buf.clear();
            self.open_box(id.clone());
            self.box_edit.made = Some(None);
            self.ed.selection = vec![id];
        }
        if !self.ed.tool_locked {
            self.ed.tool = Tool::Select;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: DRAW-001, DATA-005
    #[test]
    fn sample_parses_and_round_trips() {
        let s = Scene::parse(SAMPLE_SCENE).unwrap();
        assert_eq!(s.elements.len(), 5);
        assert_eq!(s.elements[1].text.as_deref(), Some("Idea"));
        let back: Value = serde_json::from_str(&s.to_json()).unwrap();
        assert_eq!(back["type"], "excalidraw");
        assert_eq!(back["elements"][2]["endArrowhead"], "triangle");
        assert_eq!(back["elements"][0]["roundness"]["type"], 3);
        assert_eq!(back["elements"][1]["fontFamily"], 1);
        let with_unknown = SAMPLE_SCENE.replacen("\"source\": \"shale\"", "\"source\": \"x\", \"custom\": 5", 1);
        let s2 = Scene::parse(&with_unknown).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&s2.to_json()).unwrap()["custom"], 5);
    }

    // spec: DRAW-001, DATA-005
    #[test]
    fn new_elements_have_excalidraw_fields() {
        let mut d = DrawingDoc::new(PathBuf::from("x.excalidraw"), "");
        let e = d.new_element("arrow", Pos2::new(1.0, 2.0));
        let v = serde_json::to_value(&e).unwrap();
        for key in ["id", "type", "x", "y", "strokeColor", "backgroundColor", "fillStyle", "strokeWidth", "roughness", "opacity", "seed", "versionNonce", "isDeleted", "groupIds", "boundElements", "points", "endArrowhead"] {
            assert!(v.get(key).is_some(), "missing {key}");
        }
        let t = d.new_element("text", Pos2::ZERO);
        let tv = serde_json::to_value(&t).unwrap();
        assert!(tv.get("fontSize").is_some() && tv.get("text").is_some() && tv.get("originalText").is_some());
    }

    // spec: DATA-007
    #[test]
    fn empty_file_is_empty_scene() {
        let s = Scene::parse("").unwrap();
        assert!(s.elements.is_empty());
        assert!(s.bounds().is_none());
        assert!(Scene::parse("{not json").is_err());
    }

    // spec: DRAW-006
    #[test]
    fn undo_redo() {
        let mut d = DrawingDoc::new(PathBuf::from("x.excalidraw"), SAMPLE_SCENE);
        d.ed.selection = vec!["s1".into()];
        d.delete_selection();
        // the shape's label goes with it
        assert_eq!(d.scene.live().count(), 3);
        d.undo();
        assert_eq!(d.scene.live().count(), 5);
        d.redo();
        assert_eq!(d.scene.live().count(), 3);
    }

    // spec: DRAW-001
    #[test]
    fn an_unknown_element_is_kept_with_its_fields_and_drawn_as_a_dashed_box() {
        let frame = r##"{"id":"f1","type":"frame","x":10,"y":20,"width":300,"height":200,"angle":0,"strokeColor":"#bbb","backgroundColor":"transparent","fillStyle":"solid","strokeWidth":1,"strokeStyle":"solid","roughness":0,"opacity":100,"seed":3,"version":1,"versionNonce":1,"isDeleted":false,"groupIds":[],"frameId":null,"roundness":null,"boundElements":null,"updated":1,"link":null,"locked":false,"name":"Frame 1"}"##;
        let text = SAMPLE_SCENE.replacen("\"elements\": [", &format!("\"elements\": [{frame},"), 1);
        let s = Scene::parse(&text).unwrap();
        assert_eq!(s.elements.len(), 6);
        let back: Value = serde_json::from_str(&s.to_json()).unwrap();
        let kept = back["elements"].as_array().unwrap().iter().find(|e| e["id"] == "f1").expect("the frame is written back");
        assert_eq!((kept["type"].as_str(), kept["name"].as_str(), kept["width"].as_f64()), (Some("frame"), Some("Frame 1"), Some(300.0)));
        // drawn as a dashed box: dashes along the four sides, nothing filled
        let painter = egui::Painter::new(egui::Context::default(), egui::LayerId::background(), egui::Rect::EVERYTHING);
        let view = View { origin: Pos2::ZERO, offset: Vec2::ZERO, zoom: 1.0 };
        let mut out = Vec::new();
        paint_element(&painter, s.elements.iter().find(|e| e.id == "f1").unwrap(), &view, false, &crate::drawing::pictures::Pictures::new(), None, &mut out);
        assert!(out.len() > 8 && out.iter().all(|s| matches!(s, Shape::LineSegment { .. })), "dashes: {}", out.len());
        let (min, max) = out.iter().fold((Pos2::new(f32::MAX, f32::MAX), Pos2::ZERO), |(lo, hi), s| {
            let Shape::LineSegment { points, .. } = s else { return (lo, hi) };
            points.iter().fold((lo, hi), |(lo, hi), p| (Pos2::new(lo.x.min(p.x), lo.y.min(p.y)), Pos2::new(hi.x.max(p.x), hi.y.max(p.y))))
        });
        assert_eq!((min, max), (Pos2::new(10.0, 20.0), Pos2::new(310.0, 220.0)), "around the element's box");
    }

    // spec: DRAW-006
    #[test]
    fn undo_keeps_the_last_200_steps_and_redo_brings_them_back() {
        let mut d = DrawingDoc::new(PathBuf::from("x.excalidraw"), SAMPLE_SCENE);
        // 250 changes of the first element, each one step
        for i in 1..=250 {
            d.snapshot();
            d.scene.elements[0].x = i as f64;
        }
        assert_eq!(d.history.undo_len(), 200, "the oldest steps are dropped");
        let mut undone = 0;
        while d.history.can_undo() {
            d.undo();
            undone += 1;
        }
        assert_eq!(undone, 200);
        assert_eq!(d.scene.elements[0].x, 50.0, "the state 200 steps back is the oldest one that is kept");
        d.undo();
        assert_eq!(d.scene.elements[0].x, 50.0, "nothing further back");
        for _ in 0..200 {
            d.redo();
        }
        assert_eq!(d.scene.elements[0].x, 250.0, "redo returns to the last state");
    }

    // spec: DRAW-002
    #[test]
    fn the_hand_drawn_look_is_the_same_every_time_for_a_seed_and_another_for_another_seed() {
        let scene = Scene::parse(SAMPLE_SCENE).unwrap();
        let painter = egui::Painter::new(egui::Context::default(), egui::LayerId::background(), egui::Rect::EVERYTHING);
        let view = View { origin: Pos2::ZERO, offset: Vec2::ZERO, zoom: 1.0 };
        let none = crate::drawing::pictures::Pictures::new();
        let shapes_of = |e: &Element| {
            let mut out = Vec::new();
            paint_element(&painter, e, &view, false, &none, None, &mut out);
            out
        };
        // the hachure rectangle and the cross-hatched ellipse: strokes and hatch lines wobble, but the same way each time
        for e in [&scene.elements[0], &scene.elements[3]] {
            let first = shapes_of(e);
            assert!(first.len() > 4, "a hand-drawn outline and its hatching: {}", first.len());
            assert_eq!(first, shapes_of(e), "painted twice: the same shapes ({})", e.id);
            let mut other = e.clone();
            other.seed += 1;
            assert_ne!(first, shapes_of(&other), "another seed wobbles another way ({})", e.id);
        }
    }

    #[test]
    fn hit_testing() {
        let s = Scene::parse(SAMPLE_SCENE).unwrap();
        assert!(hit(&s.elements[0], Pos2::new(100.0, 100.0), 4.0));
        assert!(!hit(&s.elements[0], Pos2::new(1000.0, 100.0), 4.0));
        assert!(hit(&s.elements[2], Pos2::new(340.0, 96.0), 4.0));
        assert!(!hit(&s.elements[2], Pos2::new(340.0, 140.0), 4.0));
    }

    // spec: DRAW-002
    #[test]
    fn hatching_stays_inside() {
        let poly = vec![Pos2::new(0.0, 0.0), Pos2::new(100.0, 0.0), Pos2::new(100.0, 50.0), Pos2::new(0.0, 50.0)];
        let lines = hatch_lines(&poly, 8.0, -0.7);
        assert!(!lines.is_empty());
        for l in lines {
            for p in l {
                assert!(p.x > -0.5 && p.x < 100.5 && p.y > -0.5 && p.y < 50.5);
            }
        }
    }
}
