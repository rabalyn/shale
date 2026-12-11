//! Drawing a person's colour where there is a surface (PPL-010): a dot that is one colour, or a split of two with a soft blend (left half
//! the group colour, right half the personal colour).

use super::Surface;
use crate::themes::mix;
use eframe::egui::{self, Pos2, Shape};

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
