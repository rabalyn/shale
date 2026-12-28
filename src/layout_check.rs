//! A check of what a frame draws for layout faults, for tests only (DEV-240): text cut sideways by its
//! clip rectangle, texts and controls drawn over each other, and controls or windows outside the
//! window. It reads the output of a frame (the clipped shapes, in the order they are painted, and the
//! accessibility tree) and changes nothing. The tables of views and conditions are in
//! `views_ui_tests`; other window harnesses (mail, feeds, the card beside a link list) use
//! [`assert_clean`] from their own tests.
//!
//! What is no finding: a text shortened with an ellipsis, a text cut at the top or bottom (lists
//! scroll), text in the text editor (notes and code), invisible text, the same words drawn twice at
//! almost the same place (an imitated bold), selection and cursor marks (rectangles, not text),
//! anything that an opaque fill painted in between hides (a dialog, a menu or a popup over the page),
//! what a drawn graph crowds together (see [`canvases`]) and what is cut because it lies in an area
//! that scrolls sideways (the test names those, such as the lanes of a board).
//!
//! A real fault that is not fixed yet is one entry of [`KNOWN`]; a view is never changed to make the
//! check pass.

mod picture;
mod self_ui_tests;
mod views_ui_tests;

use crate::app::ShaleApp;
use eframe::egui::accesskit::Role;
use eframe::egui::epaint::text::PlacedRow;
use eframe::egui::epaint::{ClippedShape, TextShape};
use eframe::egui::{self, Color32, CornerRadius, FullOutput, Pos2, Rect, Shape, Vec2};

/// How far (points) a thing may stick out before it counts as cut or outside.
const SLACK: f32 = 1.0;
/// How far the edges of a painted frame may differ from the widget's own rectangle.
const SAME: f32 = 2.5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    CutText,
    CutControl,
    Overlap,
    Mark,
    Outside,
}

#[derive(Debug)]
pub(crate) struct Finding {
    pub kind: Kind,
    pub what: String,
    pub at: Rect,
}

/// How far a text may stick out of its clip rectangle: the box of its glyphs has a little air.
const TEXT_SLACK: f32 = 2.0;
/// The number of dots, not part of a control, from which on they are a drawn graph.
const GRAPH: usize = 12;

/// The faults of the views that are known and not fixed: (view; kind; a part of the finding's words;
/// severity, the place in the code and what is seen). An entry that no frame of its view reports any
/// more fails the test, so the list stays true.
const KNOWN: &[(&str, Kind, &str, &str)] = &[
    ("mail with an account", Kind::CutText, "Select a message to read it", "low, src/mail/view.rs: the hint of the reading pane does not wrap at 18 pt, 140 %, German"),
    ("tasks", Kind::CutText, "\"Show done\"", "medium, src/panels.rs (tasks view): at 18 pt and 140 % the filter row and the task rows do not wrap, cut at the right"),
    ("tasks", Kind::CutControl, "\"Show done\"", "medium, src/panels.rs (tasks view): at 18 pt and 140 % the filter row and the task rows do not wrap, cut at the right"),
    ("tasks", Kind::CutText, "\"Only with due date\"", "medium, src/panels.rs (tasks view): at 18 pt and 140 % the filter row and the task rows do not wrap, cut at the right"),
    ("tasks", Kind::CutControl, "\"Only with due date\"", "medium, src/panels.rs (tasks view): at 18 pt and 140 % the filter row and the task rows do not wrap, cut at the right"),
    ("tasks", Kind::CutText, "Open the graph (ribbon)", "medium, src/panels.rs (tasks view): at 18 pt and 140 % the filter row and the task rows do not wrap, cut at the right"),
    ("tasks", Kind::CutText, "Press Ctrl+P and jump", "medium, src/panels.rs (tasks view): at 18 pt and 140 % the filter row and the task rows do not wrap, cut at the right"),
    ("tasks", Kind::CutText, "Tick this task in the task list", "medium, src/panels.rs (tasks view): at 18 pt and 140 % the filter row and the task rows do not wrap, cut at the right"),
    ("tasks", Kind::CutText, "due 2099-12-31", "medium, src/panels.rs (tasks view): at 18 pt and 140 % the filter row and the task rows do not wrap, cut at the right"),
    ("boards", Kind::Overlap, "over the Button \"Export PDF…\"", "medium, src/board/view.rs: at 18 pt and 140 % the row of board buttons does not wrap, names and buttons lie over each other"),
    ("boards", Kind::Overlap, "over the Button \"Edit file\"", "medium, src/board/view.rs: at 18 pt and 140 % the row of board buttons does not wrap, names and buttons lie over each other"),
    ("boards", Kind::Overlap, "over the Button \"▾\"", "medium, src/board/view.rs: at 18 pt and 140 % the row of board buttons does not wrap, names and buttons lie over each other"),
    ("boards", Kind::Overlap, "over the Button \"+ Add lane\"", "medium, src/board/view.rs: at 18 pt and 140 % the row of board buttons does not wrap, names and buttons lie over each other"),
    ("boards", Kind::CutText, "\"Export PDF…\"", "medium, src/board/view.rs: at 18 pt and 140 % the row of board buttons does not wrap, names and buttons lie over each other"),
    ("boards", Kind::CutControl, "\"Export PDF…\"", "medium, src/board/view.rs: at 18 pt and 140 % the row of board buttons does not wrap, names and buttons lie over each other"),
    ("boards", Kind::CutText, "\"Writing and finding\"", "high, src/board/view.rs: smallest window at 18 pt and 140 %, the board is wider than its pane and its left part is cut off"),
    ("boards", Kind::CutText, "\"#userguide\"", "high, src/board/view.rs: smallest window at 18 pt and 140 %, the board is wider than its pane and its left part is cut off"),
    ("boards", Kind::CutText, "\"Formulas and the formula builder\"", "high, src/board/view.rs: smallest window at 18 pt and 140 %, the board is wider than its pane and its left part is cut off"),
    ("boards", Kind::CutText, "\"#math\"", "high, src/board/view.rs: smallest window at 18 pt and 140 %, the board is wider than its pane and its left part is cut off"),
    ("boards", Kind::CutText, "\"Notes and links\"", "high, src/board/view.rs: smallest window at 18 pt and 140 %, the board is wider than its pane and its left part is cut off"),
    ("boards", Kind::CutText, "\"Reading view\"", "high, src/board/view.rs: smallest window at 18 pt and 140 %, the board is wider than its pane and its left part is cut off"),
    ("unlinked", Kind::CutText, "\"Date changed (new to old)\"", "low, src/unlinked/mod.rs: at 18 pt and 140 % the row of modes and the sort box is cut at the right"),
    ("unlinked", Kind::CutText, "\"To approve (0)\"", "low, src/unlinked/mod.rs: at 18 pt and 140 % the row of modes and the sort box is cut at the right"),
    ("unlinked", Kind::CutControl, "\"To approve (0)\"", "low, src/unlinked/mod.rs: at 18 pt and 140 % the row of modes and the sort box is cut at the right"),
    ("drawing", Kind::CutControl, "\"Pull together\"", "medium, src/drawing/connect.rs: smallest window at 18 pt and 140 %, the bottom toolbar is wider than the pane"),
    ("drawing", Kind::CutControl, "\"Redo\"", "medium, src/drawing/connect.rs: smallest window at 18 pt and 140 %, the bottom toolbar is wider than the pane"),
];

/// One set of conditions of the table (DEV-240).
pub(crate) struct Condition {
    pub name: &'static str,
    /// the window in pixels; the size in points is this divided by the zoom
    window: Vec2,
    /// the size of every font, or the default ones
    font: Option<f32>,
    zoom: f32,
    language: &'static str,
}

/// The smallest window Shale lets a person make (`main::MIN_WINDOW`).
const SMALLEST: Vec2 = Vec2::new(1280.0, 720.0);
const USUAL: Vec2 = Vec2::new(1500.0, 900.0);

/// Every value of window size, font and language is in two of the four, and every pair of values of
/// two of them is in one.
pub(crate) const CONDITIONS: [Condition; 4] = [
    Condition { name: "usual, normal font, English", window: USUAL, font: None, zoom: 1.0, language: "en" },
    Condition { name: "usual, 18 pt at 140 %, German", window: USUAL, font: Some(18.0), zoom: 1.4, language: "de" },
    Condition { name: "smallest, normal font, German", window: SMALLEST, font: None, zoom: 1.0, language: "de" },
    Condition { name: "smallest, 18 pt at 140 %, English", window: SMALLEST, font: Some(18.0), zoom: 1.4, language: "en" },
];

impl Condition {
    pub(crate) fn size(&self) -> Vec2 {
        self.window / self.zoom
    }

    pub(crate) fn screen(&self) -> Rect {
        Rect::from_min_size(Pos2::ZERO, self.size())
    }

    /// Sets the settings and the zoom; the next frames follow.
    pub(crate) fn apply(&self, app: &mut ShaleApp, ctx: &egui::Context) {
        app.cfg.interface.language = self.language.to_string();
        if let Some(size) = self.font {
            app.cfg.fonts.all.size = size;
        }
        ctx.set_zoom_factor(self.zoom);
        ctx.enable_accesskit();
    }
}

/// The frames of one test: the findings no entry of [`KNOWN`] covers, and the entries that were met.
#[derive(Default)]
pub(crate) struct Look {
    views: Vec<String>,
    met: Vec<usize>,
    found: Vec<String>,
}

impl Look {
    /// Checks one frame of `view`; `sideways` are the areas of the window that scroll sideways.
    pub(crate) fn frame(&mut self, view: &str, condition: &str, ctx: &egui::Context, out: &FullOutput, screen: Rect, sideways: &[Rect]) {
        self.views.push(view.to_string());
        let mut open = vec![];
        let all = findings(out, screen, sideways);
        for f in &all {
            match KNOWN.iter().position(|(v, k, part, _)| *v == view && *k == f.kind && f.what.contains(part)) {
                Some(known) => self.met.push(known),
                None => open.push(f),
            }
        }
        if !open.is_empty() {
            picture::save(ctx, out, screen, &open, &format!("{view} {condition}"));
        }
        self.found.extend(open.iter().map(|f| format!("{view} [{condition}]: {:?} {} at {:?}", f.kind, f.what, f.at)));
    }

    /// Fails on a finding that is not known, and on a known fault that no frame of its view showed.
    pub(crate) fn finish(self) {
        assert!(self.found.is_empty(), "{} layout findings:\n{}", self.found.len(), self.found.join("\n"));
        let gone: Vec<&str> = (0..KNOWN.len()).filter(|i| self.views.iter().any(|v| v == KNOWN[*i].0) && !self.met.contains(i)).map(|i| KNOWN[i].3).collect();
        assert!(gone.is_empty(), "known faults that are not seen any more, take them out of KNOWN:\n{}", gone.join("\n"));
    }
}

struct Text {
    /// the place in the painting order
    at: usize,
    words: String,
    pos: Pos2,
    /// the glyphs of each row, not clipped
    ink: Vec<Rect>,
    clip: Rect,
    elided: bool,
}

struct Fill {
    at: usize,
    /// the painted part
    seen: Rect,
    rect: Rect,
    clip: Rect,
    opaque: bool,
    /// a frame of a window or popup: stroked and rounded
    framed: bool,
}

struct Dot {
    at: usize,
    seen: Rect,
    clip: Rect,
}

#[derive(Default)]
struct Painted {
    texts: Vec<Text>,
    fills: Vec<Fill>,
    dots: Vec<Dot>,
}

/// Whether the row draws something a person sees.
fn visible(row: &PlacedRow, text: &TextShape) -> bool {
    text.opacity_factor > 0.0
        && row.visuals.mesh.vertices.iter().any(|v| {
            let colour = text.override_text_color.unwrap_or(if v.color == Color32::PLACEHOLDER { text.fallback_color } else { v.color });
            colour.a() > 0
        })
}

fn collect(shape: &Shape, clip: Rect, at: &mut usize, to: &mut Painted) {
    *at += 1;
    let here = *at;
    match shape {
        Shape::Vec(v) => v.iter().for_each(|s| collect(s, clip, at, to)),
        Shape::Text(t) if t.angle == 0.0 => {
            let ink: Vec<Rect> = t.galley.rows.iter().filter(|r| r.visuals.mesh_bounds.is_positive() && visible(r, t)).map(|r| r.visuals.mesh_bounds.translate(t.pos.to_vec2() + r.pos.to_vec2())).collect();
            if !ink.is_empty() {
                to.texts.push(Text { at: here, words: t.galley.text().to_string(), pos: t.pos, ink, clip, elided: t.galley.elided });
            }
        }
        Shape::Rect(r) => {
            let framed = r.stroke.width > 0.0 && r.corner_radius != CornerRadius::ZERO;
            to.fills.push(Fill { at: here, seen: r.rect.intersect(clip), rect: r.rect, clip, opaque: r.fill.a() >= 250, framed });
        }
        Shape::Circle(c) if c.fill.a() >= 250 => {
            let seen = Rect::from_center_size(c.center, Vec2::splat(2.0 * c.radius)).intersect(clip);
            to.dots.push(Dot { at: here, seen, clip });
        }
        _ => {}
    }
}

struct Control {
    role: Role,
    label: String,
    rect: Rect,
}

/// The widgets a person works with, and the places of the multi-line editors.
fn controls(out: &FullOutput) -> (Vec<Control>, Vec<Rect>) {
    let (mut controls, mut editors) = (vec![], vec![]);
    let tree = out.platform_output.accesskit_update.as_ref().expect("accessibility is on");
    for (_, n) in &tree.nodes {
        let Some(b) = n.bounds() else { continue };
        let rect = Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32));
        let role = n.role();
        match role {
            Role::MultilineTextInput => editors.push(rect),
            Role::Button | Role::TextInput | Role::CheckBox | Role::RadioButton | Role::ComboBox | Role::Slider | Role::SpinButton | Role::Link => {
                controls.push(Control { role, label: n.label().or_else(|| n.value()).unwrap_or_default().to_string(), rect });
            }
            _ => {}
        }
    }
    (controls, editors)
}

/// The drawn graphs: where many dots that are no part of a control share a clip rectangle, the area
/// of their names. Names and dots lie over each other and run over the edge there by design.
fn canvases(dots: &[Dot], controls: &[Control]) -> Vec<Rect> {
    let free: Vec<&Dot> = dots.iter().filter(|d| !controls.iter().any(|c| c.rect.contains(d.seen.center()))).collect();
    let mut found: Vec<(Rect, Rect, usize)> = vec![];
    for d in free {
        match found.iter_mut().find(|(clip, ..)| *clip == d.clip) {
            Some((_, of, n)) => (*of, *n) = (of.union(d.seen), *n + 1),
            None => found.push((d.clip, d.seen, 1)),
        }
    }
    found.into_iter().filter(|f| f.2 >= GRAPH).map(|(clip, of, _)| of.expand2(Vec2::new(200.0, 30.0)).intersect(clip)).collect()
}

/// Whether the finding is what an area that scrolls sideways cuts off.
fn scrolled_away(f: &Finding, sideways: &[Rect]) -> bool {
    matches!(f.kind, Kind::CutText | Kind::CutControl | Kind::Outside) && sideways.iter().any(|a| a.y_range().contains(f.at.center().y) && (f.at.min.x < a.min.x + SLACK || f.at.max.x > a.max.x - SLACK))
}

pub(crate) fn findings(out: &FullOutput, screen: Rect, sideways: &[Rect]) -> Vec<Finding> {
    let mut painted = Painted::default();
    let mut at = 0;
    for ClippedShape { clip_rect, shape, .. } in &out.shapes {
        collect(shape, *clip_rect, &mut at, &mut painted);
    }
    let (controls, editors) = controls(out);
    let mut found = vec![];
    cut_texts(&painted, &editors, &mut found);
    text_over_text(&painted, &editors, &mut found);
    text_over_control(&painted, &controls, &editors, &mut found);
    marks_over_text(&painted, &mut found);
    outside(&painted, &controls, screen, &mut found);
    let graphs = canvases(&painted.dots, &controls);
    found.retain(|f| {
        let crowded = matches!(f.kind, Kind::CutText | Kind::Overlap | Kind::Mark) && graphs.iter().any(|g| g.intersects(f.at));
        !crowded && !scrolled_away(f, sideways)
    });
    found
}

fn in_editor(editors: &[Rect], r: Rect) -> bool {
    editors.iter().any(|e| e.contains(r.center()))
}

/// Whether two rectangles share more than a sliver: less is the padding of glyphs.
fn over(a: Rect, b: Rect) -> Option<Rect> {
    let both = a.intersect(b);
    (both.width() > 2.0 && both.height() > 2.5).then_some(both)
}

fn same(a: Rect, b: Rect) -> bool {
    (a.min - b.min).abs().max_elem() <= SAME && (a.max - b.max).abs().max_elem() <= SAME
}

/// Whether an opaque fill painted between the two hides `area`; a fill that is `own` (the frame of the
/// control in question) does not count.
fn hidden_between(fills: &[Fill], a: usize, b: usize, area: Rect, own: Option<Rect>) -> bool {
    let (from, to) = (a.min(b), a.max(b));
    fills.iter().any(|f| f.opaque && f.at > from && f.at < to && f.seen.contains_rect(area) && !own.is_some_and(|o| same(f.rect, o)))
}

fn cut_texts(painted: &Painted, editors: &[Rect], found: &mut Vec<Finding>) {
    for t in painted.texts.iter().filter(|t| !t.elided) {
        let cut = t.ink.iter().find(|ink| {
            let seen = ink.intersect(t.clip);
            let partly = seen.width() > 0.0 && seen.height() > SLACK;
            partly && (ink.min.x < t.clip.min.x - TEXT_SLACK || ink.max.x > t.clip.max.x + TEXT_SLACK)
        });
        if let Some(ink) = cut.filter(|ink| !in_editor(editors, ink.intersect(t.clip))) {
            found.push(Finding { kind: Kind::CutText, what: format!("{:?} (clip {:?})", t.words, t.clip), at: *ink });
        }
    }
}

fn text_over_text(painted: &Painted, editors: &[Rect], found: &mut Vec<Finding>) {
    for (i, a) in painted.texts.iter().enumerate() {
        for b in &painted.texts[i + 1..] {
            // an imitated bold: the same words once more, a hair beside the first
            if a.words == b.words && (a.pos - b.pos).length() <= 1.5 {
                continue;
            }
            let shared = a.ink.iter().flat_map(|x| b.ink.iter().filter_map(move |y| over(x.intersect(a.clip), y.intersect(b.clip)))).next();
            let Some(area) = shared else { continue };
            let both_in_editor = in_editor(editors, a.ink[0]) && in_editor(editors, b.ink[0]);
            if !both_in_editor && !hidden_between(&painted.fills, a.at, b.at, area, None) {
                found.push(Finding { kind: Kind::Overlap, what: format!("{:?} over {:?}", b.words, a.words), at: area });
            }
        }
    }
}

/// A text that is not a control's own label but lies partly on the control. Only controls with a painted
/// frame: without one the painting order is not known, and their label is a text of its own.
fn text_over_control(painted: &Painted, controls: &[Control], editors: &[Rect], found: &mut Vec<Finding>) {
    for c in controls {
        let Some(frame) = painted.fills.iter().find(|f| same(f.rect, c.rect)) else { continue };
        for t in &painted.texts {
            let shared = t.ink.iter().find_map(|ink| {
                let ink = ink.intersect(t.clip);
                over(ink, frame.seen).filter(|_| !c.rect.expand(2.0).contains_rect(ink))
            });
            let Some(area) = shared else { continue };
            let both_in_editor = in_editor(editors, c.rect) && in_editor(editors, t.ink[0]);
            if !both_in_editor && !hidden_between(&painted.fills, frame.at, t.at, area, Some(c.rect)) {
                found.push(Finding { kind: Kind::Overlap, what: format!("{:?} over the {:?} {:?}", t.words, c.role, c.label), at: area });
            }
        }
    }
}

/// A filled circle (a node, a badge) that a text is not wholly inside of.
fn marks_over_text(painted: &Painted, found: &mut Vec<Finding>) {
    for d in &painted.dots {
        for t in &painted.texts {
            let shared = t.ink.iter().find_map(|ink| {
                let ink = ink.intersect(t.clip);
                let both = ink.intersect(d.seen);
                (both.width() > 1.0 && both.height() > 1.0 && !d.seen.expand(SLACK).contains_rect(ink)).then_some(both)
            });
            let Some(area) = shared else { continue };
            if !hidden_between(&painted.fills, d.at, t.at, area, None) {
                found.push(Finding { kind: Kind::Mark, what: format!("a dot over {:?}", t.words), at: area });
            }
        }
    }
}

/// Whether `rect` sticks out of `clip` to the left or the right.
fn sticks_out(rect: Rect, clip: Rect) -> bool {
    rect.min.x < clip.min.x - SLACK || rect.max.x > clip.max.x + SLACK
}

/// Controls outside the window, controls whose frame is cut sideways, and windows or popups that reach
/// outside the window.
fn outside(painted: &Painted, controls: &[Control], screen: Rect, found: &mut Vec<Finding>) {
    for c in controls.iter().filter(|c| c.rect.is_positive()) {
        let level = c.rect.max.y > screen.min.y && c.rect.min.y < screen.max.y;
        if level && (c.rect.max.x > screen.max.x + SLACK || c.rect.min.x < screen.min.x - SLACK) {
            found.push(Finding { kind: Kind::Outside, what: format!("{:?} {:?}", c.role, c.label), at: c.rect });
        } else if let Some(f) = painted.fills.iter().find(|f| same(f.rect, c.rect) && f.seen.is_positive() && sticks_out(c.rect, f.clip)) {
            found.push(Finding { kind: Kind::CutControl, what: format!("{:?} {:?} (clip {:?})", c.role, c.label, f.clip), at: c.rect });
        }
    }
    let windows = painted.fills.iter().filter(|f| f.opaque && f.framed && f.clip.contains_rect(screen.shrink(SLACK)));
    for f in windows.filter(|f| f.rect.width() < screen.width() && !screen.expand(SLACK).contains_rect(f.rect)) {
        found.push(Finding { kind: Kind::Outside, what: "the frame of a window or popup".to_string(), at: f.rect });
    }
}
