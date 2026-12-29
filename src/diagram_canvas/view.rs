//! The view of a canvas: the world to screen transform, the camera that pans and zooms it (fit on
//! open, the wheel, the zoom buttons), the view that fits a content into a rect, the canvas
//! background, the dotted grid and the zoom controls.

use super::chrome::{panel_frame, UiRects};
use eframe::egui::{self, Color32, Pos2, Rect, Ui, Vec2};

const MIN_ZOOM: f32 = 0.1;
const MAX_ZOOM: f32 = 10.0;
/// The smallest zoom `fit_rect` gives: a transform with zoom 0 has no way back to the world.
const MIN_FIT_ZOOM: f32 = 1e-6;

/// How far from the origin, either way, a canvas looks at anything, in world units. An f32 holds every whole number only up to 2^24
/// (about 1.7e7), so farther out nothing can be placed or drawn to the point, and a view fitted to it would show nothing else
/// (DRAW-047). What lies farther out, or is no number, is not fitted, painted or hit; the file keeps it.
pub const REACH: f32 = 1.0e7;

/// How far out a hand can put something: short of `REACH`, so that its own size still fits.
pub const HAND_REACH: f32 = REACH * 0.99;

/// A place a hand points at, held at the edge.
pub fn keep_point(p: Pos2) -> Pos2 {
    Pos2::new(p.x.clamp(-HAND_REACH, HAND_REACH), p.y.clamp(-HAND_REACH, HAND_REACH))
}

/// A move by hand of what lies in `held`: it stops at the edge, and what already lies beyond it is not pushed.
pub fn keep_move(held: Rect, by: Vec2) -> Vec2 {
    let one = |min: f32, max: f32, by: f32| by.clamp((-HAND_REACH - min).min(0.0), (HAND_REACH - max).max(0.0));
    Vec2::new(one(held.min.x, held.max.x, by.x), one(held.min.y, held.max.y, by.y))
}

/// Whether this world coordinate or length is within reach; NaN and infinity are not.
pub fn within_reach(v: f64) -> bool {
    v.abs() <= f64::from(REACH)
}

/// Whether the whole of this box is within reach.
pub fn rect_within_reach(r: Rect) -> bool {
    [r.min.x, r.min.y, r.max.x, r.max.y].into_iter().all(|v| within_reach(v.into()))
}

/// A number a file gives for a line width, a letter size or the like, as it is drawn: from 0 to `max`; NaN and negative ones are 0.
pub fn bounded(v: f64, max: f32) -> f32 {
    if v >= 0.0 {
        (v as f32).min(max)
    } else {
        0.0
    }
}

/// A pan offset the camera can keep: finite, and no farther than a fit of something within reach needs.
fn kept(offset: Vec2) -> Vec2 {
    let axis = |v: f32| if v.is_nan() { 0.0 } else { v.clamp(-2.0 * REACH, 2.0 * REACH) };
    Vec2::new(axis(offset.x), axis(offset.y))
}

/// World → screen transform.
#[derive(Clone, Copy)]
pub struct View {
    pub origin: Pos2,
    pub offset: Vec2,
    pub zoom: f32,
}

impl View {
    pub fn to_screen(self, p: Pos2) -> Pos2 {
        self.origin + (p.to_vec2() + self.offset) * self.zoom
    }

    pub fn to_world(self, p: Pos2) -> Pos2 {
        ((p - self.origin) / self.zoom - self.offset).to_pos2()
    }
}

/// The view that shows `content` (world coordinates) in the middle of `rect` (screen), grown by
/// `margin` world units on every side, at the zoom that fits it but at most `max_zoom`. A content out of reach shows the origin.
pub fn fit_rect(content: Rect, rect: Rect, margin: f32, max_zoom: f32) -> View {
    let content = if rect_within_reach(content) { content } else { Rect::from_min_size(Pos2::ZERO, Vec2::ZERO) };
    let b = content.expand(margin);
    let zoom = (rect.width() / b.width()).min(rect.height() / b.height()).min(max_zoom).max(MIN_FIT_ZOOM);
    let shown = b.size() * zoom;
    View { origin: rect.center() - shown / 2.0, offset: -b.min.to_vec2(), zoom }
}

/// The colour of the canvas under a diagram: near black on a dark theme, white on a light one.
pub fn canvas_background(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(18, 18, 18)
    } else {
        Color32::WHITE
    }
}

/// Where a canvas looks: the pan offset (world units), the zoom, and whether the first fit is done.
pub struct Camera {
    pub offset: Vec2,
    pub zoom: f32,
    centered: bool,
}

impl Default for Camera {
    fn default() -> Self {
        Camera { offset: Vec2::ZERO, zoom: 1.0, centered: false }
    }
}

impl Camera {
    /// The transform for a canvas drawn into `rect`.
    pub fn view(&self, rect: Rect) -> View {
        View { origin: rect.min, offset: self.offset, zoom: self.zoom }
    }

    /// The first frame: show the whole content (`bounds` gives its box in world coordinates, none when empty; it is only called for the first fit).
    pub fn fit_once(&mut self, rect: Rect, bounds: impl FnOnce() -> Option<Rect>) {
        if !self.centered {
            self.centered = true;
            if let Some(b) = bounds().filter(|b| rect_within_reach(*b)) {
                let z = (rect.width() / (b.width() + 120.0)).min(rect.height() / (b.height() + 200.0)).clamp(MIN_ZOOM, 1.0);
                self.zoom = z;
                self.offset = rect.size() / 2.0 / z - b.center().to_vec2();
            } else {
                self.offset = Vec2::new(260.0, 120.0);
            }
        }
    }

    /// Fit the content again at the next `fit_once`.
    pub fn refit(&mut self) {
        self.centered = false;
    }

    /// Move the content with the pointer by `screen_delta` screen pixels.
    pub fn pan(&mut self, screen_delta: Vec2) {
        self.offset = kept(self.offset + screen_delta / self.zoom);
    }

    /// Zoom by `factor` (kept between 10% and 1000%) so the world point under the screen point `at` stays there.
    pub fn zoom_at(&mut self, canvas: Rect, at: Pos2, factor: f32) {
        if factor.is_nan() {
            return;
        }
        let view = self.view(canvas);
        let before = view.to_world(at);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let after = View { zoom: self.zoom, ..view }.to_world(at);
        self.offset = kept(self.offset + (after - before));
    }

    /// Zoom by `factor` about the middle of the canvas.
    pub fn zoom_about(&mut self, canvas: Rect, factor: f32) {
        self.zoom_at(canvas, canvas.center(), factor);
    }

    /// Wheel: scroll pans, ctrl+wheel / pinch zooms about the pointer.
    pub fn wheel(&mut self, ui: &Ui, rect: Rect, resp: &egui::Response) {
        if resp.contains_pointer() {
            let (zoom_delta, scroll, hover) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta(), i.pointer.hover_pos()));
            if zoom_delta != 1.0 {
                if let Some(hp) = hover {
                    self.zoom_at(rect, hp, zoom_delta);
                }
            } else if scroll != Vec2::ZERO {
                self.pan(scroll);
            }
        }
    }
}

/// The dotted grid behind a canvas.
pub fn paint_grid(painter: &egui::Painter, rect: Rect, view: &View, dark: bool) {
    let grid = 20.0 * view.zoom;
    if grid > 7.0 {
        let dot = if dark { Color32::from_gray(42) } else { Color32::from_gray(222) };
        let start = view.to_screen(Pos2::ZERO);
        let ox = (start.x - rect.min.x).rem_euclid(grid);
        let oy = (start.y - rect.min.y).rem_euclid(grid);
        let mut y = rect.min.y + oy;
        while y < rect.max.y {
            let mut x = rect.min.x + ox;
            while x < rect.max.x {
                painter.circle_filled(Pos2::new(x, y), 0.9, dot);
                x += grid;
            }
            y += grid;
        }
    }
}

/// The panel with the zoom buttons (zoom out, reset to 100%, zoom in, fit), recorded in `rects`.
pub fn zoom_controls(ui: &mut Ui, canvas: Rect, dark: bool, camera: &mut Camera, rects: &mut UiRects) {
    panel_frame(dark).show(ui, |ui| {
        ui.horizontal(|ui| {
            let b = ui.button(" − ");
            rects.push("zoom-out", b.rect);
            if b.on_hover_text("Zoom out").clicked() {
                camera.zoom_about(canvas, 1.0 / 1.2);
            }
            let b = ui.button(format!("{:.0}%", camera.zoom * 100.0));
            rects.push("zoom-reset", b.rect);
            if b.on_hover_text("Reset zoom to 100%").clicked() {
                camera.zoom_about(canvas, 1.0 / camera.zoom);
            }
            let b = ui.button(" + ");
            rects.push("zoom-in", b.rect);
            if b.on_hover_text("Zoom in").clicked() {
                camera.zoom_about(canvas, 1.2);
            }
            let b = ui.button("Fit");
            rects.push("fit", b.rect);
            if b.on_hover_text("Show the whole drawing").clicked() {
                camera.refit();
            }
        });
    });
}
