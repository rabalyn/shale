//! Drawing a person's colour where there is a surface (PPL-010): a dot that is one colour, or a split of two with a soft blend (left half
//! the group colour, right half the personal colour).

use super::Surface;
use crate::themes::mix;
use eframe::egui::{self, Color32, Pos2, Rect, Shape};

/// How many corners the round mesh of a split dot has.
const CORNERS: u32 = 24;
/// How much of the width the blend between the two halves takes (0 to 1).
const BLEND: f32 = 0.5;

/// A round dot of `radius` at `center`: one colour, or the halves of a split with a blend between them.
pub fn dot(painter: &egui::Painter, center: Pos2, radius: f32, surface: Surface) {
    match surface {
        Surface::One(c) => {
            painter.circle_filled(center, radius, c);
        }
        Surface::Split { left, right } => {
            // a fan whose corners take the mix of the two colours by how far right they lie, so the middle is soft
            let at = |x: f32| mix(left, right, (x / BLEND * 0.5 + 0.5).clamp(0.0, 1.0));
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(center, at(0.0));
            for i in 0..=CORNERS {
                let a = std::f32::consts::TAU * i as f32 / CORNERS as f32;
                let dir = egui::vec2(a.cos(), a.sin());
                mesh.colored_vertex(center + dir * radius, at(dir.x));
            }
            for k in 1..=CORNERS {
                mesh.add_triangle(0, k, k + 1);
            }
            painter.add(Shape::mesh(mesh));
        }
    }
}

/// The underline of a link whose person has a split colour, one strip under each of the `rects` (a link that wraps has one per row):
/// the left part in `left`, the right part in `right`, a soft blend between them (the same blend as [`dot`]). `alpha` is how much of
/// the colour shows (the underline of a link is paler than its text).
pub fn split_underline(rects: &[Rect], left: Color32, right: Color32, alpha: f32) -> Vec<Shape> {
    rects
        .iter()
        .filter(|r| r.width() > 0.0)
        .map(|r| {
            // four stops: the left colour to a quarter of the width, the right one from three quarters
            let stops = [(0.0, left), (0.25, left), (0.75, right), (1.0, right)];
            let (top, bottom) = (r.max.y - 1.5, r.max.y - 0.5);
            let mut mesh = egui::Mesh::default();
            for (t, colour) in stops {
                let x = r.min.x + r.width() * t;
                let colour = colour.gamma_multiply(alpha);
                mesh.colored_vertex(Pos2::new(x, top), colour);
                mesh.colored_vertex(Pos2::new(x, bottom), colour);
            }
            for k in 0..3u32 {
                let i = k * 2;
                mesh.add_triangle(i, i + 1, i + 2);
                mesh.add_triangle(i + 1, i + 3, i + 2);
            }
            Shape::mesh(mesh)
        })
        .collect()
}
