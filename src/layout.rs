//! Window layout: ribbon, sidebars, tab bar, the note/drawing/tasks/graph views and status bar.

mod resize_keys;

use crate::app::panes::{drag_weights, pane_widths, BORDER_W, MIN_PANE_W};
use crate::app::{graph_event, handle_editor_action, handle_reader_action, muted, Action, LeftPanel, Modal, ShaleApp, TabMarks, View};
use crate::markdown;
use crate::reader;
use crate::sidebar::Item;
use crate::theme;
use crate::vault::rel_to_string;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Icon {
    Files,
    Search,
    Graph,
    Tasks,
    Boards,
    Drawing,
    /// two boxes and the line between them (EXT-513)
    Diagram,
    Switcher,
    Settings,
    Tags,
    NewNote,
    NewFolder,
    Collapse,
    Back,
    Forward,
    Book,
    Pencil,
    Preview,
    Close,
    Pin,
    Plus,
    SidebarLeft,
    SidebarRight,
    Sort,
    Calendar,
    Import,
    Mail,
    Social,
    Chat,
    /// the forge accounts: a branching line (FRG-132)
    Forge,
    Backlinks,
    Outgoing,
    Outline,
    LocalGraph,
    CalendarPanel,
    History,
    Thread,
    /// the focus timer: a stopwatch (FOCUS-007)
    FocusTimer,
    /// the ticket of an add-on's icon (EXT-417)
    Ticket,
    /// a rack of servers, for a source of devices (EXT-434)
    Server,
    /// a picture, for a source of photos (EXT-434)
    Picture,
    Cart,
    /// an add-on that names no icon the host knows: a puzzle piece (EXT-417)
    Addon,
    Keymap,
    Unlinked,
    Trash,
    /// the vault switcher (VAULT-030)
    Vault,
    /// a symbolic link in the file list: two links of a chain (VAULT-008)
    Link,
    /// the icon of a callout type (EDIT-161)
    Callout(crate::callout::Kind),
}

/// The pencil, with a line under it for a drawing.
fn paint_pencil(p: &egui::Painter, underlined: bool, cx: Pos2, w: f32, c: Color32, s: Stroke) {
    let a = cx + Vec2::new(-w * 0.3, w * 0.3);
    let b = cx + Vec2::new(w * 0.25, -w * 0.25);
    let n = Vec2::new(w * 0.09, w * 0.09);
    p.add(Shape::closed_line(vec![a, a + Vec2::new(n.x * 1.2, -n.y * 0.2) + Vec2::new(0.0, -n.y * 1.4), b - Vec2::new(n.x, 0.0) + Vec2::new(0.0, -n.y * 0.0), b, b + Vec2::new(n.x * 0.2, n.y * 1.2), a + Vec2::new(n.x * 1.6, 0.0)], s));
    if underlined {
        p.line_segment([cx + Vec2::new(-w * 0.35, w * 0.42), cx + Vec2::new(w * 0.35, w * 0.42)], Stroke::new(1.0, c.gamma_multiply(0.6)));
    }
}

/// The diagram icon: two boxes and the line between them.
fn paint_diagram(p: &egui::Painter, cx: Pos2, w: f32, s: Stroke) {
    let size = Vec2::new(w * 0.34, w * 0.26);
    let upper = Rect::from_min_size(cx - Vec2::new(w * 0.36, w * 0.34), size);
    let lower = Rect::from_min_size(cx + Vec2::new(w * 0.02, w * 0.08), size);
    for b in [upper, lower] {
        p.add(Shape::closed_line(vec![b.left_top(), b.right_top(), b.right_bottom(), b.left_bottom()], s));
    }
    let (from, to) = (upper.center_bottom(), lower.left_center());
    p.line_segment([from, Pos2::new(from.x, to.y)], s);
    p.line_segment([Pos2::new(from.x, to.y), to], s);
}

/// The search icon: a lens and its handle.
fn paint_search(p: &egui::Painter, cx: Pos2, w: f32, s: Stroke) {
    p.circle_stroke(cx - Vec2::splat(w * 0.08), w * 0.26, s);
    p.line_segment([cx + Vec2::splat(w * 0.12), cx + Vec2::splat(w * 0.36)], s);
}

/// The forge icon: a line that forks, the trunk below, two branches above, a dot at each end.
fn paint_forge(p: &egui::Painter, cx: Pos2, w: f32, s: Stroke, c: Color32) {
    let (base, left, right) = (cx + Vec2::new(0.0, w * 0.34), cx + Vec2::new(-w * 0.24, -w * 0.3), cx + Vec2::new(w * 0.24, -w * 0.3));
    let fork = cx + Vec2::new(0.0, w * 0.08);
    p.line_segment([base, fork], s);
    p.line_segment([fork, left], s);
    p.line_segment([fork, right], s);
    for dot in [base, left, right] {
        p.circle_filled(dot, w * 0.07, c);
    }
}

/// A clock face with its hands.
fn paint_history(p: &egui::Painter, cx: Pos2, w: f32, s: Stroke) {
    p.circle_stroke(cx, w * 0.34, s);
    p.line_segment([cx, cx + Vec2::new(0.0, -w * 0.2)], s);
    p.line_segment([cx, cx + Vec2::new(w * 0.15, w * 0.08)], s);
}

/// A ticket (EXT-417): the card with a notch in each side and the line where it is torn.
fn paint_ticket(p: &egui::Painter, cx: Pos2, w: f32, s: Stroke) {
    let (l, r, t, b) = (cx.x - w * 0.38, cx.x + w * 0.38, cx.y - w * 0.24, cx.y + w * 0.24);
    let n = w * 0.09;
    p.add(Shape::closed_line(
        vec![Pos2::new(l, t), Pos2::new(r, t), Pos2::new(r, cx.y - n), Pos2::new(r - n, cx.y), Pos2::new(r, cx.y + n), Pos2::new(r, b), Pos2::new(l, b), Pos2::new(l, cx.y + n), Pos2::new(l + n, cx.y), Pos2::new(l, cx.y - n)],
        s,
    ));
    for y in [-0.14_f32, 0.0, 0.14] {
        p.line_segment([cx + Vec2::new(w * 0.1, (y - 0.04) * w), cx + Vec2::new(w * 0.1, (y + 0.04) * w)], s);
    }
}

/// A rack (EXT-434): two servers, each with its light.
fn paint_server(p: &egui::Painter, cx: Pos2, w: f32, s: Stroke, c: Color32) {
    for y in [-0.18_f32, 0.18] {
        let unit = Rect::from_center_size(cx + Vec2::new(0.0, y * w), Vec2::new(w * 0.72, w * 0.28));
        p.rect_stroke(unit, CornerRadius::same(1), s, StrokeKind::Middle);
        p.circle_filled(unit.left_center() + Vec2::new(w * 0.14, 0.0), w * 0.05, c);
    }
}

/// A picture (EXT-434): the frame, a sun and a mountain.
fn paint_picture(p: &egui::Painter, cx: Pos2, w: f32, s: Stroke, c: Color32) {
    let frame = Rect::from_center_size(cx, Vec2::new(w * 0.76, w * 0.6));
    p.rect_stroke(frame, CornerRadius::same(1), s, StrokeKind::Middle);
    p.circle_filled(cx + Vec2::new(-w * 0.18, -w * 0.12), w * 0.06, c);
    p.line_segment([cx + Vec2::new(-w * 0.3, w * 0.22), cx + Vec2::new(w * 0.08, -w * 0.08)], s);
    p.line_segment([cx + Vec2::new(w * 0.08, -w * 0.08), cx + Vec2::new(w * 0.32, w * 0.16)], s);
}

/// A shopping cart (EXT-417): the handle, a basket that narrows downwards and two wheels.
fn paint_cart(p: &egui::Painter, cx: Pos2, w: f32, s: Stroke) {
    let at = |x: f32, y: f32| cx + Vec2::new(x * w, y * w);
    p.add(Shape::line(vec![at(-0.44, -0.32), at(-0.31, -0.32), at(-0.16, 0.14), at(0.29, 0.14), at(0.41, -0.18), at(-0.26, -0.18)], s));
    for x in [-0.1_f32, 0.25] {
        p.circle_stroke(at(x, 0.32), w * 0.06, s);
    }
}

/// A puzzle piece (EXT-417): a square with a knob on top and one on the right.
fn paint_puzzle(p: &egui::Painter, cx: Pos2, w: f32, s: Stroke) {
    let body = Rect::from_min_max(Pos2::new(cx.x - w * 0.34, cx.y - w * 0.14), Pos2::new(cx.x + w * 0.14, cx.y + w * 0.34));
    p.rect_stroke(body, CornerRadius::same(1), s, StrokeKind::Middle);
    p.circle_stroke(Pos2::new(body.center().x, body.min.y - w * 0.09), w * 0.1, s);
    p.circle_stroke(Pos2::new(body.max.x + w * 0.09, body.center().y), w * 0.1, s);
}

/// The icons that only an add-on names (EXT-417, EXT-434); any other is the puzzle piece.
fn paint_of_an_addon(p: &egui::Painter, cx: Pos2, w: f32, s: Stroke, icon: Icon) {
    match icon {
        Icon::Ticket => paint_ticket(p, cx, w, s),
        Icon::Server => paint_server(p, cx, w, s, s.color),
        Icon::Picture => paint_picture(p, cx, w, s, s.color),
        Icon::Cart => paint_cart(p, cx, w, s),
        _ => paint_puzzle(p, cx, w, s),
    }
}

/// The icon that a name of a link source or of an add-on means, painted into `r` (EDIT-330).
pub(crate) fn paint_named(p: &egui::Painter, r: Rect, name: &str, c: Color32) {
    paint_icon(p, r, crate::addon_ui::ribbon::icon_named(Some(name)), c);
}

pub fn paint_icon(p: &egui::Painter, r: Rect, icon: Icon, c: Color32) {
    let s = Stroke::new(1.5, c);
    let cx = r.center();
    let w = r.width();
    match icon {
        Icon::Callout(kind) => crate::callout::icons::paint(p, r, kind, c),
        Icon::Files => {
            let b = Rect::from_center_size(cx + Vec2::new(0.0, 1.0), Vec2::new(w * 0.8, w * 0.6));
            p.add(Shape::closed_line(vec![b.left_top(), b.left_top() + Vec2::new(w * 0.28, 0.0), b.left_top() + Vec2::new(w * 0.36, w * 0.1), b.right_top() + Vec2::new(0.0, w * 0.1), b.right_bottom(), b.left_bottom()], s));
        }
        Icon::Search => paint_search(p, cx, w, s),
        Icon::Graph => {
            let a = cx + Vec2::new(-w * 0.3, w * 0.2);
            let b = cx + Vec2::new(w * 0.3, w * 0.25);
            let c2 = cx + Vec2::new(w * 0.05, -w * 0.3);
            p.line_segment([a, c2], s);
            p.line_segment([b, c2], s);
            p.line_segment([a, b], s);
            for q in [a, b, c2] {
                p.circle_filled(q, w * 0.1, c);
            }
        }
        Icon::Boards => {
            // three lanes side by side, with cards of different heights
            for (k, h) in [0.55_f32, 0.35, 0.7].into_iter().enumerate() {
                let x = cx.x + (k as f32 - 1.0) * w * 0.3;
                let lane = Rect::from_min_size(Pos2::new(x - w * 0.11, cx.y - w * 0.32), Vec2::new(w * 0.22, h * w * 0.8));
                p.rect_stroke(lane, CornerRadius::same(1), s, StrokeKind::Inside);
            }
        }
        Icon::Keymap => {
            // a keyboard: the case with two rows of keys and the space bar
            let b = Rect::from_center_size(cx, Vec2::new(w * 0.8, w * 0.5));
            p.rect_stroke(b, CornerRadius::same(2), s, StrokeKind::Middle);
            for y in [-0.17_f32, -0.07] {
                for k in 0..4 {
                    p.circle_filled(cx + Vec2::new((k as f32 - 1.5) * w * 0.16, y * w), w * 0.035, c);
                }
            }
            p.line_segment([cx + Vec2::new(-w * 0.22, w * 0.12), cx + Vec2::new(w * 0.22, w * 0.12)], s);
        }
        Icon::Link => {
            for dx in [-0.17f32, 0.17] {
                let b = Rect::from_center_size(cx + Vec2::new(w * dx, 0.0), Vec2::new(w * 0.5, w * 0.3));
                p.rect_stroke(b, CornerRadius::same((w * 0.15) as u8), s, StrokeKind::Middle);
            }
        }
        Icon::Unlinked => {
            // two notes with a broken line between them
            for dx in [-0.27f32, 0.27] {
                p.circle_stroke(cx + Vec2::new(w * dx, 0.0), w * 0.14, s);
            }
            p.line_segment([cx + Vec2::new(-w * 0.1, 0.0), cx + Vec2::new(-w * 0.03, 0.0)], s);
            p.line_segment([cx + Vec2::new(w * 0.03, 0.0), cx + Vec2::new(w * 0.1, 0.0)], s);
        }
        Icon::Trash => {
            // a bin: the lid with its handle and the tapering body
            p.line_segment([cx + Vec2::new(-w * 0.3, -w * 0.22), cx + Vec2::new(w * 0.3, -w * 0.22)], s);
            p.line_segment([cx + Vec2::new(-w * 0.1, -w * 0.22), cx + Vec2::new(-w * 0.1, -w * 0.32)], s);
            p.line_segment([cx + Vec2::new(w * 0.1, -w * 0.22), cx + Vec2::new(w * 0.1, -w * 0.32)], s);
            p.line_segment([cx + Vec2::new(-w * 0.1, -w * 0.32), cx + Vec2::new(w * 0.1, -w * 0.32)], s);
            let body = [cx + Vec2::new(-w * 0.24, -w * 0.22), cx + Vec2::new(-w * 0.18, w * 0.32), cx + Vec2::new(w * 0.18, w * 0.32), cx + Vec2::new(w * 0.24, -w * 0.22)];
            for pair in body.windows(2) {
                p.line_segment([pair[0], pair[1]], s);
            }
            p.line_segment([cx + Vec2::new(0.0, -w * 0.1), cx + Vec2::new(0.0, w * 0.2)], s);
        }
        Icon::LocalGraph => {
            // the graph around one note: a ring of neighbours round the note in the middle
            p.circle_stroke(cx, w * 0.34, Stroke::new(1.0, c.gamma_multiply(0.55)));
            for k in 0..3 {
                let a = std::f32::consts::TAU * (k as f32 / 3.0 + 0.08);
                let q = cx + Vec2::angled(a) * (w * 0.34);
                p.line_segment([cx, q], s);
                p.circle_filled(q, w * 0.07, c);
            }
            p.circle_filled(cx, w * 0.14, c);
        }
        Icon::CalendarPanel => {
            // a month grid with today's cell filled
            let b = Rect::from_center_size(cx, Vec2::splat(w * 0.66));
            p.rect_stroke(b, CornerRadius::same(2), s, StrokeKind::Middle);
            for k in [1.0f32 / 3.0, 2.0 / 3.0] {
                p.line_segment([Pos2::new(b.min.x + b.width() * k, b.min.y), Pos2::new(b.min.x + b.width() * k, b.max.y)], Stroke::new(1.0, c.gamma_multiply(0.55)));
                p.line_segment([Pos2::new(b.min.x, b.min.y + b.height() * k), Pos2::new(b.max.x, b.min.y + b.height() * k)], Stroke::new(1.0, c.gamma_multiply(0.55)));
            }
            p.rect_filled(Rect::from_min_size(Pos2::new(b.min.x + b.width() / 3.0, b.min.y + b.height() / 3.0), b.size() / 3.0), CornerRadius::ZERO, c);
        }
        Icon::Tasks | Icon::Tags => {
            let b = Rect::from_center_size(cx, Vec2::splat(w * 0.66));
            p.rect_stroke(b, CornerRadius::same(3), s, StrokeKind::Middle);
            if matches!(icon, Icon::Tasks) {
                p.add(Shape::line(vec![b.left_center() + Vec2::new(w * 0.12, 0.0), b.center_bottom() - Vec2::new(w * 0.05, w * 0.16), b.right_top() + Vec2::new(-w * 0.12, w * 0.14)], s));
            } else {
                p.text(cx, Align2::CENTER_CENTER, "#", FontId::proportional(w * 0.6), c);
            }
        }
        Icon::Drawing | Icon::Pencil => paint_pencil(p, matches!(icon, Icon::Drawing), cx, w, c, s),
        Icon::Diagram => paint_diagram(p, cx, w, s),
        Icon::Switcher | Icon::NewNote => {
            let b = Rect::from_center_size(cx, Vec2::new(w * 0.56, w * 0.72));
            p.add(Shape::closed_line(vec![b.left_top(), b.right_top() - Vec2::new(w * 0.16, 0.0), b.right_top() + Vec2::new(0.0, w * 0.16), b.right_bottom(), b.left_bottom()], s));
            if matches!(icon, Icon::NewNote) {
                p.line_segment([cx - Vec2::new(w * 0.12, -w * 0.08), cx + Vec2::new(w * 0.12, w * 0.08)], s);
                p.line_segment([cx + Vec2::new(0.0, -w * 0.04), cx + Vec2::new(0.0, w * 0.2)], s);
            } else {
                for k in 0..3 {
                    let y = b.min.y + w * 0.25 + k as f32 * w * 0.14;
                    p.line_segment([Pos2::new(b.min.x + w * 0.1, y), Pos2::new(b.max.x - w * 0.1, y)], Stroke::new(1.0, c));
                }
            }
        }
        Icon::NewFolder => {
            paint_icon(p, r, Icon::Files, c);
            p.line_segment([cx + Vec2::new(-w * 0.12, w * 0.08), cx + Vec2::new(w * 0.12, w * 0.08)], s);
            p.line_segment([cx + Vec2::new(0.0, -w * 0.04), cx + Vec2::new(0.0, w * 0.2)], s);
        }
        Icon::Vault => {
            // a box with a lid: the vault
            let b = Rect::from_center_size(cx + Vec2::new(0.0, w * 0.04), Vec2::new(w * 0.78, w * 0.7));
            p.rect_stroke(b, CornerRadius::same(2), s, StrokeKind::Middle);
            p.line_segment([b.left_top() + Vec2::new(0.0, w * 0.2), b.right_top() + Vec2::new(0.0, w * 0.2)], s);
        }
        Icon::Settings => {
            p.circle_stroke(cx, w * 0.16, s);
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::TAU / 8.0;
                let d = Vec2::angled(a);
                p.line_segment([cx + d * w * 0.26, cx + d * w * 0.38], Stroke::new(2.2, c));
            }
            p.circle_stroke(cx, w * 0.27, Stroke::new(1.2, c));
        }
        Icon::Collapse => {
            for dy in [-0.15f32, 0.15] {
                let y = cx.y + dy * w;
                p.add(Shape::line(vec![Pos2::new(cx.x - w * 0.25, y + w * 0.12 * dy.signum()), Pos2::new(cx.x, y - w * 0.0), Pos2::new(cx.x + w * 0.25, y + w * 0.12 * dy.signum())], s));
            }
        }
        Icon::Back | Icon::Forward => {
            let d = if matches!(icon, Icon::Back) { -1.0 } else { 1.0 };
            p.add(Shape::line(vec![cx + Vec2::new(-d * w * 0.12, -w * 0.25), cx + Vec2::new(d * w * 0.13, 0.0), cx + Vec2::new(-d * w * 0.12, w * 0.25)], s));
        }
        Icon::Book => {
            let l = Rect::from_min_max(cx + Vec2::new(-w * 0.38, -w * 0.28), cx + Vec2::new(0.0, w * 0.3));
            let rr = Rect::from_min_max(cx + Vec2::new(0.0, -w * 0.28), cx + Vec2::new(w * 0.38, w * 0.3));
            p.rect_stroke(l, CornerRadius::same(1), s, StrokeKind::Middle);
            p.rect_stroke(rr, CornerRadius::same(1), s, StrokeKind::Middle);
        }
        Icon::Preview => {
            // an eye: the markdown preview
            let pts = |sign: f32| {
                (0..=8).map(move |k| {
                    let t = k as f32 / 8.0 * 2.0 - 1.0;
                    cx + Vec2::new(t * w * 0.4, sign * (1.0 - t * t) * w * 0.24)
                })
            };
            p.add(Shape::line(pts(-1.0).collect(), s));
            p.add(Shape::line(pts(1.0).collect(), s));
            p.circle_filled(cx, w * 0.11, c);
        }
        Icon::Close => {
            p.line_segment([cx - Vec2::splat(w * 0.22), cx + Vec2::splat(w * 0.22)], s);
            p.line_segment([cx + Vec2::new(-w * 0.22, w * 0.22), cx + Vec2::new(w * 0.22, -w * 0.22)], s);
        }
        Icon::Pin => {
            // a drawing pin: the head, the body and the needle
            let head = Rect::from_center_size(cx + Vec2::new(0.0, -w * 0.18), Vec2::new(w * 0.5, w * 0.34));
            p.rect_stroke(head, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            p.line_segment([cx + Vec2::new(0.0, w * 0.0), cx + Vec2::new(0.0, w * 0.36)], s);
        }
        Icon::Plus => {
            p.line_segment([cx - Vec2::new(w * 0.28, 0.0), cx + Vec2::new(w * 0.28, 0.0)], s);
            p.line_segment([cx - Vec2::new(0.0, w * 0.28), cx + Vec2::new(0.0, w * 0.28)], s);
        }
        Icon::Calendar => {
            let b = Rect::from_center_size(cx + Vec2::new(0.0, 1.0), Vec2::new(w * 0.72, w * 0.62));
            p.rect_stroke(b, CornerRadius::same(2), s, StrokeKind::Middle);
            p.line_segment([Pos2::new(b.min.x, b.min.y + w * 0.16), Pos2::new(b.max.x, b.min.y + w * 0.16)], s);
            for k in [0.3f32, 0.7] {
                let x = b.min.x + b.width() * k;
                p.line_segment([Pos2::new(x, b.min.y - w * 0.08), Pos2::new(x, b.min.y + w * 0.06)], s);
            }
            for (i, j) in [(0, 0), (1, 0), (2, 0), (0, 1), (1, 1)] {
                p.circle_filled(Pos2::new(b.min.x + b.width() * (0.25 + 0.25 * i as f32), b.min.y + w * 0.3 + w * 0.15 * j as f32), w * 0.04, c);
            }
        }
        Icon::Import => {
            // an arrow down into a tray
            let top = cx.y - w * 0.32;
            let tip = cx.y + w * 0.08;
            p.line_segment([Pos2::new(cx.x, top), Pos2::new(cx.x, tip)], s);
            p.line_segment([Pos2::new(cx.x - w * 0.16, tip - w * 0.16), Pos2::new(cx.x, tip)], s);
            p.line_segment([Pos2::new(cx.x + w * 0.16, tip - w * 0.16), Pos2::new(cx.x, tip)], s);
            let y = cx.y + w * 0.06;
            let b = cx.y + w * 0.3;
            p.add(Shape::line(vec![Pos2::new(cx.x - w * 0.34, y), Pos2::new(cx.x - w * 0.34, b), Pos2::new(cx.x + w * 0.34, b), Pos2::new(cx.x + w * 0.34, y)], s));
        }
        Icon::Mail => {
            // an envelope
            let b = Rect::from_center_size(cx, Vec2::new(w * 0.72, w * 0.52));
            p.rect_stroke(b, CornerRadius::same(2), s, StrokeKind::Middle);
            p.add(Shape::line(vec![b.left_top(), cx + Vec2::new(0.0, w * 0.06), b.right_top()], s));
        }
        Icon::Chat => {
            // a round bubble with three dots and a tail
            p.circle_stroke(cx - Vec2::new(0.0, w * 0.04), w * 0.36, s);
            p.line_segment([cx + Vec2::new(-w * 0.2, w * 0.28), cx + Vec2::new(-w * 0.34, w * 0.44)], s);
            p.line_segment([cx + Vec2::new(-w * 0.34, w * 0.44), cx + Vec2::new(-w * 0.04, w * 0.33)], s);
            for dx in [-0.17f32, 0.0, 0.17] {
                p.circle_filled(cx + Vec2::new(w * dx, -w * 0.04), w * 0.04, c);
            }
        }
        Icon::Forge => paint_forge(p, cx, w, s, c),
        Icon::Social => {
            // a speech bubble with two lines of text
            let b = Rect::from_center_size(cx - Vec2::new(0.0, w * 0.07), Vec2::new(w * 0.8, w * 0.56));
            let tail = b.min.x + w * 0.14;
            p.add(Shape::closed_line(vec![b.left_top(), b.right_top(), b.right_bottom(), Pos2::new(tail + w * 0.26, b.max.y), Pos2::new(tail, b.max.y + w * 0.2), Pos2::new(tail, b.max.y), b.left_bottom()], s));
            for (k, len) in [0.46f32, 0.3].iter().enumerate() {
                let y = b.min.y + w * 0.17 + k as f32 * w * 0.16;
                p.line_segment([Pos2::new(b.min.x + w * 0.14, y), Pos2::new(b.min.x + w * 0.14 + w * len, y)], Stroke::new(1.0, c));
            }
        }
        Icon::Backlinks | Icon::Outgoing => {
            // a line with an arrow head: into the note (backlinks) or out of it (outgoing links)
            let (a, b) = if matches!(icon, Icon::Backlinks) { (cx + Vec2::new(w * 0.34, 0.0), cx + Vec2::new(-w * 0.34, 0.0)) } else { (cx + Vec2::new(-w * 0.34, 0.0), cx + Vec2::new(w * 0.34, 0.0)) };
            p.line_segment([a, b], s);
            let back = if b.x > a.x { -1.0 } else { 1.0 };
            p.line_segment([b, b + Vec2::new(back * w * 0.2, -w * 0.2)], s);
            p.line_segment([b, b + Vec2::new(back * w * 0.2, w * 0.2)], s);
            p.circle_filled(a, w * 0.08, c);
        }
        Icon::Outline => {
            // indented lines
            for (k, (x, len)) in [(0.0f32, 0.62f32), (0.16, 0.46), (0.16, 0.46), (0.0, 0.62)].iter().enumerate() {
                let y = cx.y + (k as f32 - 1.5) * w * 0.22;
                p.line_segment([Pos2::new(cx.x - w * 0.31 + w * x, y), Pos2::new(cx.x - w * 0.31 + w * (x + len), y)], s);
            }
        }
        Icon::Ticket | Icon::Server | Icon::Picture | Icon::Cart | Icon::Addon => paint_of_an_addon(p, cx, w, s, icon),
        Icon::History => paint_history(p, cx, w, s),
        Icon::Thread => {
            // a line through three dots: the mails of a thread
            p.line_segment([cx + Vec2::new(0.0, -w * 0.3), cx + Vec2::new(0.0, w * 0.3)], s);
            for dy in [-0.3f32, 0.0, 0.3] {
                p.circle_filled(cx + Vec2::new(0.0, w * dy), w * 0.09, c);
            }
        }
        Icon::FocusTimer => {
            // a stopwatch: a ring, a button on top and one hand
            let c = cx + Vec2::new(0.0, w * 0.04);
            p.circle_stroke(c, w * 0.3, s);
            p.line_segment([c + Vec2::new(0.0, -w * 0.3), c + Vec2::new(0.0, -w * 0.4)], s);
            p.line_segment([c + Vec2::new(-w * 0.07, -w * 0.4), c + Vec2::new(w * 0.07, -w * 0.4)], s);
            p.line_segment([c, c + Vec2::new(w * 0.14, -w * 0.12)], s);
        }
        Icon::Sort => {
            for (k, len) in [0.62f32, 0.44, 0.26].iter().enumerate() {
                let y = cx.y + (k as f32 - 1.0) * w * 0.24;
                p.line_segment([Pos2::new(cx.x - w * 0.31, y), Pos2::new(cx.x - w * 0.31 + w * len, y)], s);
            }
        }
        Icon::SidebarLeft | Icon::SidebarRight => {
            let b = Rect::from_center_size(cx, Vec2::new(w * 0.72, w * 0.6));
            p.rect_stroke(b, CornerRadius::same(2), s, StrokeKind::Middle);
            let x = if matches!(icon, Icon::SidebarLeft) { b.min.x + w * 0.24 } else { b.max.x - w * 0.24 };
            p.line_segment([Pos2::new(x, b.min.y), Pos2::new(x, b.max.y)], s);
        }
    }
}

/// A small square icon button. Returns its response.
pub fn icon_button(ui: &mut Ui, icon: Icon, size: f32, active: bool, tip: &str) -> egui::Response {
    icon_button_sense(ui, icon, size, active, tip, Sense::click())
}

/// `icon_button` with another kind of mouse handling (the menubar icons can be dragged).
pub fn icon_button_sense(ui: &mut Ui, icon: Icon, size: f32, active: bool, tip: &str, sense: Sense) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(size), sense);
    let hovered = resp.hovered();
    if active {
        ui.painter().rect_filled(r, CornerRadius::same(5), theme::palette().bg_active);
    } else if hovered {
        ui.painter().rect_filled(r, CornerRadius::same(5), theme::palette().bg_hover);
    }
    let c = if active {
        theme::palette().accent
    } else if hovered {
        theme::palette().text_strong
    } else {
        theme::palette().muted
    };
    paint_icon(ui.painter(), r.shrink(size * 0.22), icon, c);
    if active {
        crate::clickable::hover_ring(ui, &resp);
    } else {
        crate::clickable::focus_ring(ui, &resp);
    }
    crate::script::hint(ui.ctx(), tip, r);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    crate::clickable::pointer(resp).on_hover_text(tip)
}

/// Which note with which text is shown; the properties an autosave writes do not count.
fn note_stamp(rel: &std::path::Path, text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    (rel, crate::note_props::unstamped(text)).hash(&mut h);
    h.finish()
}

impl ShaleApp {
    pub fn welcome(&mut self, ui: &mut Ui) {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::palette().bg_primary)).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.18);
                ui.label(egui::RichText::new("Shale").size(40.0).color(theme::palette().text_strong));
                ui.label(muted("A native notes vault: plain markdown files, linked together."));
                ui.add_space(28.0);
                egui::Frame::new().fill(theme::palette().bg_secondary).corner_radius(CornerRadius::same(10)).inner_margin(20).show(ui, |ui| {
                    ui.set_width(520.0);
                    // a vault is being read on a worker thread (NET-019): the progress and Cancel, and
                    // after Cancel or a failure the box is usable again
                    if let Some(name) = self.vault_load.name() {
                        ui.horizontal(|ui| {
                            ui.add(crate::spinner::Spinner::new().size(16.0));
                            ui.label(egui::RichText::new(format!("Opening {name}…")).size(16.0).color(theme::palette().text));
                            if ui.button("Cancel").clicked() {
                                self.vault_load.cancel();
                            }
                        });
                        ui.add_space(8.0);
                    } else if let Some(e) = &self.vault_load.error {
                        ui.colored_label(theme::palette().warn, e.as_str());
                        ui.add_space(8.0);
                    }
                    ui.label(egui::RichText::new("Open a folder as vault").size(16.0).color(theme::palette().text));
                    ui.label(muted("Any folder works, including an existing markdown vault. Type its path:"));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let width = (ui.available_width() - 100.0).max(120.0);
                        ui.add_enabled(!self.vault_load.is_loading(), egui::TextEdit::singleline(&mut self.welcome_path).desired_width(width));
                        // the same choice as Open… in the vault dropdown (VAULT-033, PICK-001)
                        if ui.add_enabled(!self.vault_load.is_loading(), egui::Button::new("Choose…")).on_hover_text("Choose the folder with the file picker").clicked() {
                            self.ask_vault_folder(crate::vault_menu::Purpose::Open);
                        }
                    });
                    ui.add_space(8.0);
                    ui.add_enabled_ui(!self.vault_load.is_loading(), |ui| {
                        ui.horizontal(|ui| {
                            let path = PathBuf::from(shellexpand(&self.welcome_path));
                            if ui.button("Open folder").clicked() {
                                if path.is_dir() {
                                    self.actions.push(Action::OpenVault(path.clone()));
                                } else {
                                    self.toast("That folder doesn't exist yet. Use “Create vault”.");
                                }
                            }
                            if ui.button("Create vault with sample notes").on_hover_text("The sample vault is the user guide").clicked() {
                                match crate::userguide::unpack_into(self.guide.files, &path) {
                                    Ok(()) => self.actions.push(Action::OpenVault(path.clone())),
                                    Err(e) => self.toast(format!("Could not create the vault: {e}")),
                                }
                            }
                            if ui.button(crate::i18n::tr("start-create-examples")).on_hover_text(crate::i18n::tr("start-create-examples-hover")).clicked() {
                                match crate::vault_menu::start_vault_with_examples(&path) {
                                    Ok(()) => self.actions.push(Action::OpenVault(path.clone())),
                                    Err(e) => self.toast(format!("Could not create the vault: {e}")),
                                }
                            }
                            if ui.button(crate::i18n::tr("start-create-empty")).on_hover_text(crate::i18n::tr("start-create-empty-hover")).clicked() {
                                match std::fs::create_dir_all(&path) {
                                    Ok(()) => self.actions.push(Action::OpenVault(path.clone())),
                                    Err(e) => self.toast(format!("Could not create the vault: {e}")),
                                }
                            }
                        });
                        // the same as F1 (DEV-020)
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if ui.button("Open user guide").on_hover_text("The guide is a vault: a copy of it is made in Shale's data folder, once per version, and opened (F1)").clicked() {
                                self.open_user_guide();
                            }
                        });
                    });
                });
                self.welcome_vaults(ui);
            });
        });
    }

    /// The known vaults below the box of the start screen (VAULT-022): one line each with the name
    /// as a link and the folder under it, the one opened last first. A vault whose folder is missing
    /// is greyed out with "folder not found" and **Forget** (VAULT-038); when it is the vault
    /// opened last, a line says so. Which folders are there comes from a worker, once, never from a
    /// look at the disk in every frame.
    fn welcome_vaults(&mut self, ui: &mut Ui) {
        if self.cfg.vaults.entries().is_empty() {
            return;
        }
        self.check_vault_folders();
        let p = theme::palette();
        ui.add_space(16.0);
        ui.allocate_ui_with_layout(Vec2::new(520.0, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            let last = self.cfg.vault.clone().filter(|v| self.cfg.vaults.entries().iter().any(|e| e.path == crate::known_vaults::canonical(v) && self.presence.is_missing(&e.path) == Some(true)));
            if let Some(last) = last {
                ui.colored_label(p.warn, format!("The vault opened last, {}, was not found", last.display()));
                ui.add_space(6.0);
            }
            ui.label(muted("Your vaults"));
            for e in self.cfg.vaults.entries().to_vec() {
                let shown = self.cfg.vaults.label(&e);
                let state = self.presence.is_missing(&e.path);
                let usable = state == Some(false) && !self.vault_load.is_loading();
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        let name = egui::RichText::new(shown).size(15.0).color(if state == Some(false) { ui.visuals().hyperlink_color } else { p.muted });
                        if crate::clickable::clickable_if(ui, egui::Label::new(name), usable).clicked() {
                            self.actions.push(Action::OpenVault(e.path.clone()));
                        }
                        ui.label(muted(e.path.to_string_lossy()).size(12.0));
                    });
                    match state {
                        Some(true) => {
                            ui.label(muted("folder not found"));
                            if crate::clickable::pointer(ui.button("Forget")).on_hover_text("Take it off the list; the folder is not touched").clicked() {
                                self.cfg.vaults.forget(&e.path);
                                if self.cfg.vault.as_deref().is_some_and(|v| crate::known_vaults::canonical(v) == e.path) {
                                    self.cfg.vault = None;
                                }
                                self.save_config();
                            }
                        }
                        None => {
                            ui.label(muted("checking…"));
                        }
                        Some(false) => {}
                    }
                });
            }
        });
    }

    /// Stores the width a sidebar was drawn at when a drag of its border ended (LAY-018).
    fn keep_width(&mut self, ui: &Ui, drawn: f32, left: bool) {
        let (stored, default) = if left { (self.cfg.widths.left_sidebar_width, LEFT_WIDTH) } else { (self.cfg.widths.right_sidebar_width, RIGHT_WIDTH) };
        if ui.ctx().input(|i| i.pointer.any_released()) && (drawn - stored.map_or(default, |w| w as f32)).abs() >= 1.0 {
            let width = Some(drawn.round() as u32);
            if left {
                self.cfg.widths.left_sidebar_width = width;
            } else {
                self.cfg.widths.right_sidebar_width = width;
            }
            self.save_config();
        }
    }

    pub fn layout(&mut self, ui: &mut Ui) {
        // the panels are given their state first (PERF-060)
        self.settle_tick(ui.ctx());
        self.side.clear_geometry();
        // ribbon
        let ribbon = egui::Panel::left("ribbon")
            .exact_size(44.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(theme::palette().bg_ribbon).inner_margin(egui::Margin::symmetric(6, 8)).stroke(Stroke::new(1.0, theme::palette().border)))
            .show(ui, |ui| {
                self.ribbon(ui);
            });
        // status bar
        let status = egui::Panel::bottom("status")
            .exact_size(24.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(theme::palette().bg_secondary).inner_margin(egui::Margin::symmetric(10, 3)).stroke(Stroke::new(1.0, theme::palette().border)))
            .show(ui, |ui| {
                self.status_bar(ui);
            });
        if self.cfg.show_left {
            let left = sidebar_width(self.cfg.widths.left_sidebar_width, LEFT_WIDTH, LEFT_RANGE);
            let panel = egui::Panel::left("left-sidebar").default_size(left).size_range(LEFT_RANGE);
            let panel = if std::mem::take(&mut self.side.reset_widths[0]) { panel.exact_size(LEFT_WIDTH) } else { panel };
            let panel = if let Some(w) = self.side.set_widths[0].take() { panel.exact_size(w) } else { panel };
            let shown = panel.frame(egui::Frame::new().fill(theme::palette().bg_secondary).inner_margin(egui::Margin::symmetric(8, 8)).stroke(Stroke::new(1.0, theme::palette().border))).show(ui, |ui| {
                self.vault_strip(ui);
                self.left_sidebar(ui);
            });
            self.keep_width(ui, shown.response.rect.width(), true);
        }
        if self.cfg.show_right {
            let right = sidebar_width(self.cfg.widths.right_sidebar_width, RIGHT_WIDTH, RIGHT_RANGE);
            let panel = egui::Panel::right("right-sidebar").default_size(right).size_range(RIGHT_RANGE);
            let panel = if std::mem::take(&mut self.side.reset_widths[1]) { panel.exact_size(RIGHT_WIDTH) } else { panel };
            let panel = if let Some(w) = self.side.set_widths[1].take() { panel.exact_size(w) } else { panel };
            let shown = panel.frame(egui::Frame::new().fill(theme::palette().bg_secondary).inner_margin(egui::Margin::symmetric(10, 8)).stroke(Stroke::new(1.0, theme::palette().border))).show(ui, |ui| {
                self.right_views(ui);
            });
            self.keep_width(ui, shown.response.rect.width(), false);
        }
        // the notices stand beside the ribbon and above the vault switcher of the left sidebar, else above the status bar (CFG-105)
        let switcher = self.side.vault_button.filter(|_| self.cfg.show_left);
        crate::notice_stack::set_room(ui.ctx(), ribbon.response.rect.right(), switcher.map_or(status.response.rect.top(), |r| r.top()));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::palette().bg_primary)).show(ui, |ui| {
            self.panes_ui(ui);
        });
        self.side_drag_tick(ui);
        self.side_ask_tick(ui.ctx());
    }

    /// The middle area: one pane, or several side by side with a draggable border between
    /// every two (NAV-032, NAV-034). Each pane is drawn with its tab bar in `self.tabbar`, so
    /// the drawing code does not know about panes; a press inside a pane focuses it.
    fn panes_ui(&mut self, ui: &mut Ui) {
        let n = self.panes.len();
        self.panes.note_keyboard(ui.ctx(), ui.max_rect());
        self.panes.rects.clear();
        self.panes.borders.clear();
        if n == 1 {
            let full = ui.max_rect();
            self.tab_bar(ui);
            self.view_header(ui);
            let area = body_rect(ui, full);
            let place = self.history_place(area.width());
            self.history.panel.place = Some(place);
            if place == crate::history::place::Place::Margin {
                // the history takes a column at the right edge; the note keeps the rest (HIST-001)
                let column = Rect::from_min_max(Pos2::new(area.max.x - crate::history::place::COLUMN_W, area.min.y), area.max);
                let note = Rect::from_min_max(area.min, Pos2::new(column.min.x, area.max.y));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(note).layout(egui::Layout::top_down(egui::Align::Min)));
                child.set_clip_rect(note.intersect(ui.clip_rect()));
                self.content(&mut child);
                ui.painter().line_segment([column.left_top(), column.left_bottom()], Stroke::new(1.0, theme::palette().border));
                let mut side = ui.new_child(egui::UiBuilder::new().max_rect(column.shrink2(Vec2::new(8.0, 0.0))).layout(egui::Layout::top_down(egui::Align::Min)));
                side.set_clip_rect(column.intersect(ui.clip_rect()));
                self.history_margin(&mut side);
                ui.allocate_rect(area, Sense::hover());
                crate::busy::ui::indicator(ui.ctx(), &self.busy, self.panes.below_bars(Pos2::new(note.max.x, area.min.y)));
            } else {
                in_rect(ui, area, |ui| self.content(ui));
                crate::busy::ui::indicator(ui.ctx(), &self.busy, self.panes.below_bars(area.right_top()));
            }
            return;
        }
        self.history.panel.place = Some(crate::history::place::Place::Sidebar);
        let area = ui.available_rect_before_wrap();
        let total = area.width() - BORDER_W * (n - 1) as f32;
        let widths = pane_widths(&self.panes.weights, total, MIN_PANE_W);
        let pressed = ui.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None });
        let mut clicked = None;
        let mut indicator_at = area.right_top();
        let mut x = area.min.x;
        for (i, w) in widths.iter().enumerate() {
            let rect = Rect::from_min_size(Pos2::new(x, area.min.y), Vec2::new(*w, area.height()));
            self.panes.rects.push(rect);
            x += w + BORDER_W;
            self.enter_pane(i);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(("pane", i)).layout(egui::Layout::top_down(egui::Align::Min)));
            child.set_clip_rect(rect.intersect(ui.clip_rect()));
            self.tab_bar(&mut child);
            self.view_header(&mut child);
            let body = body_rect(&child, rect);
            if i == self.panes.focused {
                in_rect(&mut child, body, |ui| self.content(ui));
            } else {
                // (the key that ticks the task under the pointer acts on the note of the focused pane, whose places these are not, TASK-012)
                crate::reader::keeping_hovered_task(ui.ctx(), || in_rect(&mut child, body, |ui| self.content(ui)));
            }
            if i + 1 == n {
                indicator_at = self.panes.below_bars(body.right_top());
            }
            if pressed.is_some_and(|p| rect.contains(p)) {
                clicked = Some(i);
            }
        }
        self.enter_pane(self.panes.focused);
        ui.allocate_rect(area, Sense::hover());
        crate::busy::ui::indicator(ui.ctx(), &self.busy, indicator_at);
        // the borders come last, so that they win where a pane reaches them
        for i in 1..n {
            let border = Rect::from_min_max(Pos2::new(self.panes.rects[i].min.x - BORDER_W, area.min.y), Pos2::new(self.panes.rects[i].min.x, area.max.y));
            self.panes.borders.push(border);
            let resp = ui.interact(border, ui.scope_id().with(("pane-border", i)), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            let line = if resp.hovered() || resp.dragged() { theme::palette().accent } else { theme::palette().border };
            ui.painter().rect_filled(Rect::from_center_size(border.center(), Vec2::new(1.0, border.height())), CornerRadius::ZERO, line);
            if resp.dragged() {
                self.panes.weights = drag_weights(&self.panes.weights, i, resp.drag_delta().x, total, MIN_PANE_W);
            }
        }
        if let Some(i) = clicked {
            self.focus_pane(i);
        }
    }

    fn ribbon(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.vertical_centered(|ui| {
            let badges = crate::key_badges::Badges::of_frame(&self.keymap, ui);
            let left = icon_button(ui, Icon::SidebarLeft, 30.0, false, "Toggle left sidebar");
            badges.paint(ui, left.rect, crate::keys::Action::SidebarLeft);
            if left.clicked() {
                self.toggle_left_sidebar();
            }
            ui.add_space(4.0);
            self.ribbon_items(ui);
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                let settings = icon_button(ui, Icon::Settings, 30.0, false, "Settings and vault (Ctrl+,)");
                badges.paint(ui, settings.rect, crate::keys::Action::Settings);
                if settings.clicked() {
                    self.open_settings(crate::settings::last_tab(ui.ctx()));
                }
                self.ribbon_vault(ui);
                let right = icon_button(ui, Icon::SidebarRight, 30.0, false, "Toggle right sidebar");
                badges.paint(ui, right.rect, crate::keys::Action::SidebarRight);
                if right.clicked() {
                    self.toggle_right_sidebar();
                }
            });
        });
    }

    /// What a click on a ribbon icon does.
    pub(crate) fn ribbon_click(&mut self, item: Item) {
        match item {
            Item::Files => {
                self.side.left = LeftPanel::Files;
                self.cfg.show_left = true;
                self.focus_editor_if_note();
            }
            Item::Search => {
                self.side.left = LeftPanel::Search;
                self.cfg.show_left = true;
                self.search.focus = true;
            }
            Item::Tags => {
                self.side.left = LeftPanel::Tags;
                self.cfg.show_left = true;
                self.focus_editor_if_note();
            }
            Item::Switcher => self.open_modal(Modal::QuickSwitch { query: String::new(), sel: 0 }),
            Item::Graph => self.actions.push(Action::ShowView(View::graph())),
            Item::Tasks => self.actions.push(Action::ShowView(View::Tasks)),
            Item::Boards => self.actions.push(Action::ShowView(View::Boards)),
            Item::Keymap => self.actions.push(Action::ShowView(View::Keymap)),
            Item::Unlinked => self.actions.push(Action::ShowView(View::Unlinked)),
            Item::Trash => self.actions.push(Action::ShowView(View::Trash)),
            Item::Source(s) => self.actions.push(Action::ShowView(s.view())),
            // a tab that shows the add-on's view already, with whatever is open in it, is the one to go to (EXT-417)
            Item::Addon(id) => {
                let Some(addon) = self.side.addons.in_use.get(id) else { return };
                let there = self.tabbar.tabs.iter().map(|t| &t.view).find(|v| addon.shows(Some(v))).cloned();
                self.actions.extend(there.or_else(|| addon.open()).map(Action::ShowView));
            }
            Item::Import => self.open_import(vec![], vec![], None),
            Item::Diagram => self.new_diagram_command(),
            Item::Drawing => {
                let f = self.current_folder();
                self.actions.push(Action::NewDrawing { folder: f, embed_into: None });
            }
            Item::NewNote => {
                let f = self.current_folder();
                self.actions.push(Action::NewNote { folder: f });
            }
            Item::Panel(p) => {
                self.toggle_peek(p);
                self.focus_editor_if_note();
            }
        }
    }

    /// The Alt keys to show on the buttons of the focused pane while Alt is held (KEY-016).
    pub(crate) fn key_badges(&self, ui: &Ui) -> crate::key_badges::Badges {
        if self.panes.drawn() == self.panes.focused {
            crate::key_badges::Badges::of_frame(&self.keymap, ui)
        } else {
            Default::default()
        }
    }

    pub(crate) fn tab_title(&self, view: &View) -> String {
        match view {
            View::Empty => "New tab".into(),
            View::Tasks => "Tasks".into(),
            View::Graph(id) => self.graphs.view(id).map_or_else(|| "Graph".into(), |v| v.title().to_string()),
            View::Boards => "Boards".into(),
            View::Keymap => "Keymap".into(),
            View::Unlinked => "Unlinked notes".into(),
            View::Trash => "Trash".into(),
            View::SettingsFile => "Settings file".into(),
            View::ReleaseNotes => "Release notes".into(),
            View::Source(s) => self.source_title(s),
            View::Note(p) | View::Drawing(p) | View::Base(p) | View::Text(p) | View::Diagram(p) => self.vault.as_ref().and_then(|v| v.shown_title(p)).unwrap_or_else(|| rel_to_string(p)),
        }
    }

    fn tab_bar(&mut self, ui: &mut Ui) {
        let h = 36.0;
        let (bar, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
        ui.painter().rect_filled(bar, CornerRadius::ZERO, theme::palette().bg_secondary);
        ui.painter().line_segment([bar.left_bottom(), bar.right_bottom()], Stroke::new(1.0, theme::palette().border));
        // the focused one of several panes has an accent line under its tab bar (NAV-032)
        let focus_line = (self.panes.len() > 1 && self.panes.drawn() == self.panes.focused).then(|| Rect::from_min_max(Pos2::new(bar.min.x, bar.max.y - 2.0), bar.max));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(Vec2::new(6.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Max)));
        child.spacing_mut().item_spacing.x = 2.0;
        let n = self.tabbar.tabs.len().max(1);
        let tab_w = ((bar.width() - 50.0) / n as f32).clamp(60.0, 220.0);
        let mut close = None;
        self.tabbar.tab_rects.clear();
        self.tabbar.tab_marks = TabMarks { focus_line, ..TabMarks::default() };
        let mut dragging = None;
        let mut dropped = None;
        let mut pin_toggle = None;
        let mut split = None;
        for i in 0..self.tabbar.tabs.len() {
            let title = self.tab_title(&self.tabbar.tabs[i].view);
            let dirty = self.tabbar.tabs[i].view.path().is_some_and(|p| self.is_dirty_at(p));
            let (r, resp) = child.allocate_exact_size(Vec2::new(tab_w, h - 6.0), Sense::click_and_drag());
            let resp = crate::clickable::ringed(&child, resp);
            let active = i == self.tabbar.active;
            let fill = if active {
                theme::palette().bg_primary
            } else if resp.hovered() {
                theme::palette().bg_hover
            } else {
                theme::palette().bg_secondary
            };
            child.painter().rect_filled(r, CornerRadius { nw: 7, ne: 7, sw: 0, se: 0 }, fill);
            if active {
                crate::clickable::hover_ring(&child, &resp);
            }
            let mut text_rect = r.shrink2(Vec2::new(10.0, 0.0));
            if self.tabbar.tabs[i].pinned {
                let pin = Rect::from_center_size(Pos2::new(text_rect.min.x + 5.0, r.center().y), Vec2::splat(12.0));
                paint_icon(child.painter(), pin, Icon::Pin, if active { theme::palette().text_strong } else { theme::palette().muted });
                text_rect.min.x += 14.0;
                self.tabbar.tab_marks.pinned.push(i);
            }
            let galley = child.painter().layout_no_wrap(title.clone(), FontId::proportional(13.0), if active { theme::palette().text_strong } else { theme::palette().muted });
            child.painter().with_clip_rect(Rect::from_min_max(text_rect.min, Pos2::new(text_rect.max.x - 18.0, text_rect.max.y))).galley(Pos2::new(text_rect.min.x, r.center().y - galley.size().y / 2.0), galley, theme::palette().text);
            let cr = Rect::from_center_size(Pos2::new(r.max.x - 14.0, r.center().y), Vec2::splat(16.0));
            let close_resp = child.interact(cr, child.scope_id().with(("tab-close", self.tabbar.tabs[i].id)), Sense::click());
            let close_resp = crate::clickable::ringed(&child, close_resp);
            self.tabbar.tab_rects.push((r, cr));
            crate::script::hint(ui.ctx(), &format!("Tab {}", i + 1), r);
            let failed = self.tabbar.tabs[i].view.path().is_some_and(|p| self.save_failed_at(p));
            if failed && dirty && !close_resp.hovered() {
                // not saved, and the save failed: a red mark instead of the grey dot (DATA-009)
                child.painter().circle_filled(cr.center(), 4.5, theme::palette().link_missing);
            } else if dirty && !close_resp.hovered() {
                child.painter().circle_filled(cr.center(), 3.5, theme::palette().muted);
            } else if resp.hovered() || active || close_resp.hovered() {
                if close_resp.hovered() {
                    child.painter().rect_filled(cr, CornerRadius::same(4), theme::palette().bg_hover);
                }
                paint_icon(child.painter(), cr.shrink(3.0), crate::layout::Icon::Close, theme::palette().muted);
            }
            if close_resp.clicked() || resp.middle_clicked() {
                close = Some(i);
            } else if resp.clicked() || resp.drag_started() {
                self.tabbar.active = i;
            }
            if resp.dragged() {
                dragging = Some(i);
            }
            if resp.drag_stopped() {
                dropped = Some(i);
            }
            let pinned = self.tabbar.tabs[i].pinned;
            crate::clickable::menu_key::context_menu(&resp, false, |ui| {
                let entry = ui.button(if pinned { "Unpin tab" } else { "Pin tab" });
                self.tabbar.tab_marks.menu_pin = Some(entry.rect);
                if entry.clicked() {
                    pin_toggle = Some((i, !pinned));
                    ui.close();
                }
                let entry = ui.button("Open in split right");
                self.tabbar.tab_marks.menu_split = Some(entry.rect);
                if entry.clicked() {
                    split = Some(i);
                    ui.close();
                }
            });
            resp.on_hover_text(title);
        }
        // the marker of the drag: where the tab lands (NAV-014, NAV-017)
        if let Some(from) = dragging.or(dropped) {
            let mids: Vec<f32> = self.tabbar.tab_rects.iter().map(|t| t.0.center().x).collect();
            if let Some(x) = child.ctx().pointer_interact_pos().map(|p| p.x) {
                let slot = self.tab_slot(from, x, &mids);
                if dropped.is_some() {
                    self.move_tab(from, slot);
                } else {
                    let at = if slot < mids.len() { self.tabbar.tab_rects[slot].0.min.x - 1.0 } else { self.tabbar.tab_rects.last().map_or(bar.min.x, |t| t.0.max.x + 1.0) };
                    let marker = Rect::from_min_max(Pos2::new(at - 1.0, bar.min.y + 6.0), Pos2::new(at + 1.0, bar.max.y - 2.0));
                    child.painter().rect_filled(marker, CornerRadius::same(1), theme::palette().accent);
                    self.tabbar.tab_marks.drop_marker = Some(marker);
                }
            }
        }
        if let Some((i, pinned)) = pin_toggle {
            self.set_tab_pinned(i, pinned);
        }
        let plus = icon_button(&mut child, Icon::Plus, 26.0, false, "New tab");
        // its key works while the focused pane shows a note (KEY-015)
        if self.tabbar.tabs.get(self.tabbar.active).is_some_and(|t| matches!(t.view, View::Note(_))) {
            self.key_badges(ui).paint(ui, plus.rect, crate::keys::Action::NoteNewTab);
        }
        if plus.clicked() {
            self.tabbar.new_tab(View::Empty);
        }
        if let Some(line) = self.tabbar.tab_marks.focus_line {
            ui.painter().rect_filled(line, CornerRadius::ZERO, theme::palette().accent);
        }
        if let Some(i) = close {
            self.actions.push(Action::CloseTab(i));
        }
        if let Some(tab) = split {
            self.actions.push(Action::SplitTabRight { pane: self.panes.drawn(), tab });
        }
    }

    /// "History of this note" and, for a note that goes to a sink, check, open and update cookie (XWIKI-106) in the note's ⋯ menu.
    fn history_and_sink_entries(&mut self, ui: &mut Ui, note: &std::path::Path) {
        if ui.button("History of this note").clicked() {
            self.actions.push(Action::History(note.to_path_buf()));
            ui.close();
        }
        if let Some(act) = self.sink_note_menu_entries(ui, note) {
            self.sink_note_act(act, note);
        }
    }

    /// The banners and bars between the toolbars and the text of the note `rel`: a conflict copy of a cloud client or of Shale, or a note that has
    /// one (NET-015), the copy of a shipped template whose original changed (TPL-024) and the bar of a note that goes to a sink (XWIKI-103).
    fn note_notices(&mut self, ui: &mut Ui, rel: &std::path::Path) {
        if let Some(notice) = self.vault.as_ref().and_then(|v| crate::app::conflict::notice(v, rel)) {
            ui.add_space(4.0);
            if let Some(a) = crate::app::conflict::banner(ui, &notice) {
                self.actions.push(a);
            }
        }
        self.template_banner(ui, rel);
        // a note in another encoding: the banner asks whether to convert it to UTF-8 (EDIT-315, ADR-0079)
        self.note_encoding_bar(ui, rel);
        self.sink_note_bar(ui, rel);
    }

    /// "Insert new … here" in the menu of the note `note`: a drawing, and the diagrams an add-on makes (EXT-516).
    fn new_drawing_entries(&mut self, ui: &mut Ui, note: &std::path::Path) {
        if ui.button("Insert new drawing here").clicked() {
            let folder = note.parent().map(|x| x.to_path_buf()).unwrap_or_default();
            self.actions.push(Action::NewDrawing { folder, embed_into: Some(note.to_path_buf()) });
            ui.close();
        }
        self.diagram_insert_entries(ui, note);
    }

    /// Back and Forward of the view header; each shows its badge only while there is a place to go (KEY-016).
    fn history_buttons(&mut self, ui: &mut Ui, can_back: bool, can_fwd: bool, badges: &crate::key_badges::Badges) {
        let tip = |name: &str, action| self.keymap.hint(action).map_or_else(|| name.to_string(), |k| format!("{name} ({k})"));
        let (back_tip, fwd_tip) = (tip("Back", crate::keys::Action::Back), tip("Forward", crate::keys::Action::Forward));
        let back = icon_button(ui, Icon::Back, 26.0, false, &back_tip);
        if can_back {
            badges.paint(ui, back.rect, crate::keys::Action::Back);
            if back.clicked() {
                self.go_back();
            }
        }
        let forward = icon_button(ui, Icon::Forward, 26.0, false, &fwd_tip);
        if can_fwd {
            badges.paint(ui, forward.rect, crate::keys::Action::Forward);
            if forward.clicked() {
                self.go_forward();
            }
        }
    }

    fn view_header(&mut self, ui: &mut Ui) {
        let Some(tab) = self.tabbar.tabs.get(self.tabbar.active) else { return };
        let view = tab.view.clone();
        // a step across tabs counts too (NAV-078)
        let can_back = !tab.back.is_empty() || self.tabbar.jump_back_target().is_some();
        let can_fwd = !tab.fwd.is_empty() || self.tabbar.jump_forward_target().is_some();
        let reading = tab.reading;
        let tab_id = tab.id;
        let badges = self.key_badges(ui);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            self.history_buttons(ui, can_back, can_fwd, &badges);
            ui.add_space(6.0);
            let crumbs = match &view {
                View::Note(p) | View::Drawing(p) | View::Base(p) | View::Text(p) | View::Diagram(p) => {
                    let s = rel_to_string(p);
                    let s = s.trim_end_matches(".md").to_string();
                    s.replace('/', "  /  ")
                }
                v => self.tab_title(v),
            };
            ui.label(egui::RichText::new(crumbs).color(theme::palette().muted).size(13.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(8.0);
                if let View::Note(p) = &view {
                    let (icon, tip) = if reading { (Icon::Pencil, "Edit (Ctrl+E)") } else { (Icon::Book, "Reading view (Ctrl+E)") };
                    let toggle = icon_button(ui, icon, 26.0, false, tip);
                    badges.paint(ui, toggle.rect, crate::keys::Action::NoteReading);
                    if toggle.clicked() {
                        self.toggle_reading_view();
                    }
                    if !reading {
                        let on = self.cfg.live_preview;
                        let preview = icon_button(ui, Icon::Preview, 26.0, on, if on { "Raw markdown" } else { "Markdown preview" });
                        badges.paint(ui, preview.rect, crate::keys::Action::NotePreview);
                        if preview.clicked() {
                            self.toggle_live_preview();
                        }
                    }
                    let p2 = p.clone();
                    let menu = ui.menu_button(egui::RichText::new("⋯").size(16.0).color(theme::palette().muted), |ui| {
                        if ui.button("Export to PDF…").clicked() {
                            self.actions.push(Action::Export(p2.clone()));
                            ui.close();
                        }
                        if ui.button("Export to Word…").clicked() {
                            self.actions.push(Action::ExportDocx(p2.clone()));
                            ui.close();
                        }
                        // the files that the note links from outside the vault (MEDIA-021)
                        let outside = self.vault.as_ref().zip(self.notes.get(&p2)).map_or(0, |(v, d)| v.outside_targets(&d.text, &p2).len());
                        let copy = ui.add_enabled_ui(outside > 0, |ui| crate::busy::ui::button(ui, &self.busy, &[&crate::app::OUTSIDE_COPY], egui::Button::new("Copy outside media into the vault"))).inner;
                        if copy.on_hover_text("Copies the pictures, PDFs, sounds and videos that this note links from outside the vault into the media folder and links the copies").clicked() {
                            self.actions.push(Action::CopyOutside { rel: p2.clone(), target: None });
                            ui.close();
                        }
                        self.new_drawing_entries(ui, &p2);
                        // a template at the cursor, in place of the selection: only in a note that is open for editing (TPL-012)
                        self.insert_template_menu(ui, &p2, reading);
                        // the file the link under the cursor or the selection names (DMS-030, DMS-048)
                        if self.vdata.settings.paperless.is_configured() {
                            if ui.button("Upload the linked file to Paperless").on_hover_text("The file that the link under the cursor, or the selected name, stands for; the Paperless link is added next to the link").clicked() {
                                self.actions.push(Action::PaperlessUploadAtCursor { note: p2.clone(), details: false });
                                ui.close();
                            }
                            if ui.button("Upload the linked file to Paperless with details…").clicked() {
                                self.actions.push(Action::PaperlessUploadAtCursor { note: p2.clone(), details: true });
                                ui.close();
                            }
                        }
                        self.history_and_sink_entries(ui, &p2);
                        // the thesis bar of this tab, on or off (EDIT-130)
                        let mut thesis_bar = self.tabbar.tabs.iter().find(|t| t.id == tab_id).is_some_and(|t| t.thesis_bar);
                        if crate::clickable::pointer(ui.checkbox(&mut thesis_bar, "Thesis tools"))
                            .on_hover_text("Show the thesis bar under the formatting toolbar for this tab: citations, references, labels, markers, parts, captions and the formula builder")
                            .changed()
                        {
                            if let Some(t) = self.tabbar.tabs.iter_mut().find(|t| t.id == tab_id) {
                                t.thesis_bar = thesis_bar;
                            }
                        }
                        if ui.button("Rename…").clicked() {
                            self.actions.push(Action::Rename(p2.clone()));
                            ui.close();
                        }
                        if ui.button("Move to trash").clicked() {
                            self.actions.push(Action::Trash(p2.clone()));
                            ui.close();
                        }
                        if ui.button("Open in new tab").clicked() {
                            self.actions.push(Action::Open { rel: p2.clone(), new_tab: true });
                            ui.close();
                        }
                    });
                    badges.paint(ui, menu.response.rect, crate::keys::Action::NoteMenu);
                    // the key of the ⋯ menu opens it (KEY-015)
                    if ui.ctx().data_mut(|d| d.remove_temp::<bool>(egui::Id::unique(("note-menu-key", tab_id)))).is_some() {
                        egui::Popup::toggle_id(ui.ctx(), egui::Popup::default_response_id(&menu.response));
                    }
                }
                if let View::Drawing(p) = &view {
                    let p2 = p.clone();
                    ui.menu_button(egui::RichText::new("⋯").size(16.0).color(theme::palette().muted), |ui| {
                        if ui.button("Export to PDF…").clicked() {
                            self.actions.push(Action::Export(p2.clone()));
                            ui.close();
                        }
                        // the pictures that the drawing embeds from outside the vault (MEDIA-031)
                        let outside = self.vault.as_ref().zip(self.drawings.get(&p2)).map_or(0, |(v, d)| crate::drawing::pictures::outside_targets(&d.scene, v, &p2).len());
                        let copy = ui.add_enabled_ui(outside > 0, |ui| crate::busy::ui::button(ui, &self.busy, &[&crate::app::OUTSIDE_COPY], egui::Button::new("Copy outside media into the vault"))).inner;
                        if copy.on_hover_text("Copies the pictures that this drawing embeds from outside the vault into the media folder and points the drawing at the copies").clicked() {
                            self.actions.push(Action::CopyOutside { rel: p2.clone(), target: None });
                            ui.close();
                        }
                        if ui.button("History of this drawing").clicked() {
                            self.actions.push(Action::History(p2.clone()));
                            ui.close();
                        }
                        if ui.button("Rename…").clicked() {
                            self.actions.push(Action::Rename(p2.clone()));
                            ui.close();
                        }
                        if ui.button("Move to trash").clicked() {
                            self.actions.push(Action::Trash(p2.clone()));
                            ui.close();
                        }
                        let mut dark = self.cfg.interface.dark_canvas;
                        if crate::clickable::pointer(ui.checkbox(&mut dark, "Dark canvas")).changed() {
                            self.cfg.interface.dark_canvas = dark;
                            self.save_config();
                        }
                    });
                }
            });
        });
        ui.add_space(2.0);
    }

    fn content(&mut self, ui: &mut Ui) {
        // only a note with bars above its text sets this again (JOB-042)
        self.panes.bars_end = None;
        let Some(view) = self.tabbar.tabs.get(self.tabbar.active).map(|t| t.view.clone()) else {
            self.empty_view(ui);
            return;
        };
        let area = ui.available_rect_before_wrap();
        match &view {
            View::Note(rel) => self.drag.add_drop_zone(area, rel.parent().map(|p| p.to_path_buf()).unwrap_or_default(), Some(rel.clone())),
            View::Source(s) => (s.descriptor().area)(self, area),
            _ => {}
        }
        // the text of a view can be copied (TXT-006): the list says which
        match crate::text_views::of_view(&view) {
            crate::text_views::Text::Shown => {
                let id = egui::Id::unique(("view-text", std::mem::discriminant(&view)));
                crate::text_select::view(ui, id, |ui| self.central_view(ui, view));
            }
            crate::text_views::Text::Not(_) => self.central_view(ui, view),
        }
    }

    fn central_view(&mut self, ui: &mut Ui, view: View) {
        match view {
            View::Empty => self.empty_view(ui),
            View::Note(rel) => self.note_view(ui, rel),
            View::Drawing(rel) => {
                self.unplaced_bar(ui, &rel);
                let keys_elsewhere = !self.pane_has_keys();
                let dark = self.cfg.interface.dark_canvas;
                let outside = self.cfg.outside_files;
                match (self.drawings.get_mut(&rel), self.vault.as_ref()) {
                    (Some(d), Some(v)) => {
                        crate::draw_editor::Document::editor_mut(d).keys_elsewhere = keys_elsewhere;
                        d.set_outside_files(outside);
                        d.cable_settings(self.cfg.interface.cable_colours, self.cfg.interface.cable_colours_by_kind, crate::shapes::cable_bases(|id| self.cfg.interface.cable_hue(id)));
                        d.set_signal_tints(self.cfg.interface.signal_tints);
                        crate::draw_editor::Document::editor_mut(d).set_libraries(self.addons_app.shapes.makers());
                        if let Some(url) = self.shape_panel.show(ui, d, self.addons_app.shapes.current(), dark) {
                            self.actions.push(Action::OpenUrl(url));
                        }
                        match d.ui(ui, dark, v) {
                            Some(crate::drawing::DrawingAction::Editor(a)) => handle_editor_action(&mut self.actions, a, &rel),
                            Some(crate::drawing::DrawingAction::ConvertCanvas) => self.actions.push(Action::ConvertCanvas { rel: rel.clone(), new_tab: false }),
                            None => {}
                        }
                        self.note_cable_choice(&rel);
                        self.note_tint_choice(&rel);
                    }
                    _ => self.actions.push(Action::Open { rel, new_tab: false }),
                }
            }
            View::Base(rel) => self.base_view(ui, rel),
            View::Text(rel) => self.text_view(ui, rel),
            View::Diagram(rel) => self.diagram_view(ui, rel),
            View::Tasks => self.tasks_view(ui),
            View::Boards => self.boards_view(ui),
            View::Keymap => self.keymap_view_tab(ui),
            View::Unlinked => self.unlinked_view(ui),
            View::Trash => self.trash_tab(ui),
            View::SettingsFile => self.settings_file_view(ui),
            View::ReleaseNotes => self.release_notes_view(ui),
            View::Source(s) => self.source_view(ui, &s),
            View::Graph(id) => {
                let cur = self.tabbar.tabs.iter().rev().find_map(|t| match &t.view {
                    View::Note(p) => Some(p.clone()),
                    _ => None,
                });
                // a view that is not in memory yet (a restored tab, a tab that was reopened) is read from its file (LINK-070)
                self.graphs.ensure(&id);
                // following the open note, the note of any pane is the open one (LINK-040)
                let follow = self.graphs.view(&id).is_some_and(|v| v.follows());
                let open = if follow { self.graphs.open.clone().or(cur) } else { cur };
                let week_monday = self.cfg.calendar.week_starts_monday;
                let types = self.settings_note_types(ui.ctx());
                let prefixes = self.cfg.search.prefixes();
                if let Some(v) = self.vault.as_ref() {
                    egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| {
                        let worker = &mut self.search_worker;
                        let click = self.graphs.split(&id).and_then(|(g, roster)| {
                            g.ui(
                                ui,
                                v,
                                open.as_deref(),
                                false,
                                crate::graph::Prefs::of(&self.vdata.settings, week_monday, roster, &types, &self.cfg.note_type_colours, prefixes),
                                crate::graph::Env { epoch: v.index_epoch(), worker, keys: &self.keymap },
                            )
                        });
                        if let Some(c) = click {
                            graph_event(&mut self.graphs, &id, &mut self.vdata, self.persist_config, &mut self.actions, c);
                        }
                    });
                }
            }
        }
    }

    fn empty_view(&mut self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.3);
            ui.label(egui::RichText::new("No file is open").size(20.0).color(theme::palette().text));
            ui.add_space(10.0);
            let folder = self.current_folder();
            if ui.link("Create new note (Ctrl+N)").clicked() {
                self.actions.push(Action::NewNote { folder: folder.clone() });
            }
            if ui.link("Go to file (Ctrl+P)").clicked() {
                self.open_modal(Modal::QuickSwitch { query: String::new(), sel: 0 });
            }
            if ui.link("Open the to-do list").clicked() {
                self.actions.push(Action::ShowView(View::Tasks));
            }
            if ui.link("New drawing").clicked() {
                self.actions.push(Action::NewDrawing { folder: folder.clone(), embed_into: None });
            }
            self.diagram_links(ui, &folder);
        });
    }

    /// The find bar of the note `rel` in the tab `active`, between the toolbars and the text (EDIT-135); over the reading view it
    /// says what the reader is to search for (EDIT-138), which is returned.
    fn note_find_bar(&mut self, ui: &mut Ui, rel: &std::path::Path, active: usize) -> Option<(crate::find::Query, Option<usize>, bool)> {
        if !self.notes.get(rel).is_some_and(|d| d.unreadable.is_none()) {
            return None;
        }
        let keys = self.find_bar_keys();
        let keys_on = !self.shortcuts_blocked();
        if self.tabbar.tabs[active].reading {
            return self.tabbar.tabs[active].editor.reader_find_bar(ui, &keys, keys_on);
        }
        if let Some(doc) = self.notes.get(rel) {
            self.tabbar.tabs[active].editor.find_bar(ui, &doc.text, &keys, keys_on, doc.reloads);
        }
        None
    }

    /// The formatting toolbar and the thesis bar above the text of the note `rel` in the tab `active`; they stay when the note scrolls (EDIT-026, EDIT-130).
    fn note_toolbars(&mut self, ui: &mut Ui, rel: &std::path::Path, active: usize) {
        // the formatting toolbar sits above the text and stays when the note scrolls (EDIT-026)
        if !self.tabbar.tabs[active].reading {
            self.note_format_bar(ui, rel, active);
            self.note_thesis_bar(ui, rel, active);
        }
    }

    /// The thesis bar of the note `rel`, a second row under the toolbar (EDIT-130), or, while it is not shown, only the list
    /// one of its keys opened.
    fn note_thesis_bar(&mut self, ui: &mut Ui, rel: &std::path::Path, active: usize) {
        let shown = self.cfg.format_toolbar && self.thesis_bar_shown(rel, active);
        if !shown && !self.tabbar.tabs[active].editor.thesis_keys_open() {
            return;
        }
        let badges = self.key_badges(ui);
        let keys = self.entry_keys();
        let editor = self.tabbar.tabs[active].editor.id;
        let look = crate::thesis_bar::Look { badges: &badges, scale: self.cfg.toolbar_size.clamp(80, 200) as f32 / 100.0, keys: &keys, editor };
        let book = self.thesis_book(rel);
        let in_book = book.is_some();
        // a chapter's captions are the top note's (ADR-0039 §3)
        let top = book.filter(|b| b.top != rel).map(|b| (crate::vault::title_of(&b.top.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).to_string(), self.note_text_of(&b.top)));
        let captions_in = top.as_ref().map(|(name, text)| crate::thesis_bar::TopNote { name, text });
        let Some(doc) = self.notes.get(rel).filter(|d| d.unreadable.is_none()) else { return };
        let tab = &mut self.tabbar.tabs[active].editor;
        let request = if shown { tab.thesis_toolbar(ui, &doc.text, in_book, captions_in, look) } else { tab.thesis_keys_without_toolbar(ui, &doc.text, in_book, captions_in, look) };
        if let Some(req) = request {
            self.thesis_request(rel, req);
        }
        if shown {
            ui.add_space(2.0);
        }
    }

    /// The formatting toolbar of the note `rel`, or, while it is hidden, only the list its key opened (EDIT-492).
    fn note_format_bar(&mut self, ui: &mut Ui, rel: &std::path::Path, active: usize) {
        let shown = self.cfg.format_toolbar;
        let dialog = self.modal.is_some();
        let editor = &mut self.tabbar.tabs[active].editor;
        // the list is over the note: it goes with the keyboard's leaving the note, and with a change of the note
        if editor.insert_keys_open() {
            if dialog || !editor.owns_keyboard(ui.ctx()) {
                editor.close_insert_keys();
            }
            editor.keep_insert_keys(note_stamp(rel, self.notes.get(rel).map_or("", |d| d.text.as_str())), ui.ctx().cumulative_pass_nr());
        }
        if !shown && !editor.insert_keys_open() {
            return;
        }
        let Some(doc) = self.notes.get(rel).filter(|d| d.unreadable.is_none()) else { return };
        let badges = self.key_badges(ui);
        let (keys, vault) = (self.entry_keys(), self.vault.as_ref());
        // the templates are read only while their list is open
        let templates = move |ui: &mut Ui| {
            let list = crate::templates::cached(ui.ctx(), vault?);
            match crate::templates::insert_menu(ui, &list) {
                Some(crate::templates::Pick::Insert(id)) => Some(id),
                _ => None,
            }
        };
        let ctx = ui.ctx().clone();
        let names = move || vault.map(|v| crate::templates::cached(&ctx, v).names_for_insert()).unwrap_or_default();
        let palettes = crate::format_bar::Palettes {
            badges: &badges,
            highlight: &self.cfg.highlight_colours,
            font: &self.cfg.font_colours,
            scale: self.cfg.toolbar_size.clamp(80, 200) as f32 / 100.0,
            text: self.tabbar.tabs[active].editor.id,
            keys: &keys,
            chosen: self.cfg.toolbar_buttons.as_deref(),
            templates: &templates,
            template_names: &names,
            icon: &paint_named,
        };
        let act = if shown {
            ui.add_space(4.0);
            let mut colours = self.vdata.state.toolbar_colours();
            let act = self.tabbar.tabs[active].editor.toolbar(ui, &doc.text, &palettes, &mut colours);
            self.vdata.state.set_toolbar_colours(colours);
            act
        } else {
            self.tabbar.tabs[active].editor.insert_keys_without_toolbar(ui, &palettes)
        };
        if let Some(act) = act {
            self.toolbar_act(ui.ctx(), rel, act);
        }
        if shown {
            ui.add_space(2.0);
        }
    }

    /// The shortcuts the find bar of a note shows (EDIT-135).
    fn find_bar_keys(&self) -> crate::find_bar::Keys {
        crate::find_bar::Keys {
            find: self.keymap.display(crate::keys::Action::NoteFind),
            replace: self.keymap.display(crate::keys::Action::NoteReplace),
            next: self.keymap.display(crate::keys::Action::NoteFindNext),
            prev: self.keymap.display(crate::keys::Action::NoteFindPrev),
        }
    }

    /// The bars above the text of the note `rel`, which do not scroll with it: the toolbars, the find bar, the bar for heading
    /// levels and the notices. Where the last of them ends is kept for the task indicator, which hangs below (JOB-042).
    /// Returns what the reading view is to search for.
    fn note_bars(&mut self, ui: &mut Ui, rel: &std::path::Path, active: usize) -> Option<(crate::find::Query, Option<usize>, bool)> {
        let start = ui.cursor().min.y;
        self.note_toolbars(ui, rel, active);
        let reader_search = self.note_find_bar(ui, rel, active);
        let mut end = ui.cursor().min.y;
        // the bar for headings that skip levels, in both views (EDIT-115)
        if let Some(doc) = self.notes.get_mut(rel).filter(|d| d.unreadable.is_none()) {
            ui.add_space(2.0);
            let before = ui.cursor().min.y;
            if doc.heading_bar.show(ui, &doc.text, self.tabbar.tabs.get_mut(active).and_then(|t| t.editor.heading_levels(&doc.text))) {
                self.actions.push(Action::ShiftHeadings(rel.to_path_buf()));
            }
            if ui.cursor().min.y > before {
                end = ui.cursor().min.y;
            }
        }
        let before = ui.cursor().min.y;
        self.note_notices(ui, rel);
        if ui.cursor().min.y > before {
            end = ui.cursor().min.y;
        }
        self.panes.bars_end = (end > start).then_some(end);
        reader_search
    }

    fn note_view(&mut self, ui: &mut Ui, rel: PathBuf) {
        if !self.notes.contains_key(&rel) {
            self.actions.push(Action::Open { rel, new_tab: false });
            return;
        }
        let fonts = self.fonts.editor();
        let base = fonts.rendered.size;
        let readable = self.cfg.readable_width;
        let ctrl = self.cfg.ctrl_to_follow;
        let dark = self.cfg.interface.dark_canvas;
        let active = self.tabbar.active;
        // the document of the note: its labels, the bibliography in effect, and in the reading view the formatted citations (#646)
        let thesis = self.thesis_view(&rel, self.tabbar.tabs[active].reading);
        // the title line: the name without `.md` and without the date prefix, which a rename keeps (VAULT-025)
        // a note with a `title:` property shows it, and editing it changes the property, not the file name (VAULT-052)
        let (display_name, kept_prefix) =
            self.vault.as_ref().and_then(|v| v.file(&rel).map(|f| (v.shown_title(&rel).unwrap_or_else(|| f.title()), crate::vault::date_prefix_of(&f.display_name()).unwrap_or_default().to_string()))).unwrap_or_default();
        let has_title_property = self.vault.as_ref().is_some_and(|v| v.title_property_of(&rel).is_some());
        let mut rename_to: Option<String> = None;
        let mut new_title: Option<String> = None;
        let mut reader_search = self.note_bars(ui, &rel, active);
        let mut area = egui::ScrollArea::vertical().id_salt(("note-scroll", self.tabbar.tabs[active].id)).auto_shrink([false, false]);
        // a restored tab is scrolled where it was left, when it is first shown (NAV-038)
        if let Some(y) = self.tabbar.tabs[active].place.restore_scroll.take() {
            area = area.vertical_scroll_offset(y);
            self.tabbar.tabs[active].editor.landing.give_way();
        }
        // the link to the item at its source, for a note of an add-on's family (EXT-125): drawn under the title, outside the text
        let source = self.source_link_of(&rel);
        let mut open_source: Option<String> = None;
        // the line at the top of the reading view, written by the reader (LINK-028)
        let reader_top = std::cell::Cell::new(None);
        let scrolled = area.show(ui, |ui| {
            let full = ui.available_width();
            let col = if readable { full.min(760.0) } else { full - 40.0 };
            let pad = ((full - col) / 2.0).max(20.0);
            ui.add_space(16.0);
            ui.horizontal_top(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.set_width(col.min(full - pad - 10.0).max(200.0));
                    // inline title (rename by editing)
                    let tab = &mut self.tabbar.tabs[active];
                    let title_id = title_follows(ui.ctx(), tab, &rel, &display_name);
                    let title = egui::TextEdit::singleline(&mut tab.title_buf).font(FontId::proportional(base * 1.9)).text_color(theme::palette().text_strong).frame(egui::Frame::NONE).desired_width(f32::INFINITY).id(title_id);
                    let tr = ui.add(title);
                    if tr.lost_focus() && tab.title_buf.trim() != display_name && !tab.title_buf.trim().is_empty() && has_title_property {
                        new_title = Some(tab.title_buf.trim().to_string());
                    } else if tr.lost_focus() && tab.title_buf.trim() != display_name && !tab.title_buf.trim().is_empty() {
                        rename_to = Some(format!("{kept_prefix}{}", tab.title_buf.trim()));
                    } else if tr.lost_focus() {
                        tab.title_buf = display_name.clone();
                    }
                    if tr.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        tab.editor.request_focus = true;
                    }
                    if let Some(link) = &source {
                        ui.add_space(2.0);
                        if crate::addon_ui::source_link::show(ui, link) {
                            open_source = Some(link.url.clone());
                        }
                    }
                    ui.add_space(8.0);
                    let reading = tab.reading;
                    let Some(vault) = self.vault.as_ref() else { return };
                    let Some(doc) = self.notes.get_mut(&rel) else { return };
                    if let Some(why) = &doc.unreadable {
                        unreadable_note(ui, why, doc.kept.as_deref());
                        return;
                    }
                    // the lists of the front matter, of the editor and of the properties card (EDIT-491)
                    self.front_hub.tick(ui.ctx(), vault, &mut self.search_worker, || self.vdata.settings.book_folders());
                    if reading {
                        let text = doc.text.clone();
                        let at = tab.editor.landing.reader_begin(ui, &rel, tab.reader_line.take());
                        let extras = reader::Extras {
                            numbers: reader::Extras::numbers_in(&text, self.cfg.numbered_headings, &thesis),
                            scroll_to: at.jump,
                            landing: at.wanted(),
                            top: Some(&reader_top),
                            properties: self.cfg.properties_in_reader,
                            card_lines: self.cfg.properties_card_lines,
                            folds: Some(std::cell::RefCell::new(crate::fold_ui::ReaderFolds { ui: &mut tab.editor.fold, props: self.cfg.properties_in_editor })),
                            thesis: Some(thesis.clone()),
                            formula_menu: true,
                            ..Default::default()
                        };
                        let pass = reader_search.take().map(|(query, current, scroll)| crate::reader_find::ReaderFind::begin(ui.ctx(), query, current, scroll));
                        let shown = crate::fonts::with_area(ui, &fonts.rendered, |ui| reader::show(ui, &text, vault, &rel, &mut reader::Caches { scenes: &mut self.scenes, media: &self.media }, (base, dark), &extras));
                        drop(extras);
                        tab.editor.landing.reader_end(ui, &rel, text.len(), at);
                        if let Some(pass) = pass {
                            tab.editor.reader_found(ui.ctx(), pass.end(ui.ctx()));
                        }
                        if let Some(a) = shown {
                            handle_reader_action(&mut self.actions, a, &rel);
                        }
                    } else {
                        tab.editor.apply_settings(&self.cfg, &self.vdata.settings, &self.media);
                        note_aids(&mut tab.editor, &thesis, &rel, &vault.root, &self.front_hub);
                        if let Some(sel) = tab.place.restore_cursor.take() {
                            tab.editor.restore_selection_chars(ui.ctx(), &doc.text, sel);
                        }
                        let (before, (changed, action)) = doc.text.edit(|t| crate::fonts::with_family(&fonts.rendered, || tab.editor.show(ui, t, vault, crate::editor::Note { rel: &rel, undo: &mut self.undo }, &fonts, ctrl)), |r| r.0);
                        tab.place.cursor = tab.editor.selection_chars(ui.ctx()).or(tab.place.cursor);
                        if changed {
                            doc.dirty = true;
                            doc.last_edit = crate::scheduler::now();
                            self.thesis.after_typing(&mut self.vault, (rel.as_path(), &*doc), &mut tab.editor, before);
                        }
                        if let Some(a) = action {
                            handle_editor_action(&mut self.actions, a, &rel);
                        }
                    }
                    ui.add_space(120.0);
                });
            });
        });
        if let Some(url) = open_source {
            self.actions.push(Action::OpenUrl(url));
        }
        self.tabbar.tabs[active].place.scroll = Some(scrolled.state.clamped_offset().y.max(0.0).floor());
        // what the outline highlights follows the line at the top; it is drawn before the note, so a change needs one more frame (LINK-028)
        let tab = &mut self.tabbar.tabs[active];
        let top = if tab.reading { reader_top.get() } else { tab.editor.top_line };
        if tab.follow.seen(&rel, top, scrolled.state.clamped_offset().y, ui.input(|i| i.time)) {
            ui.ctx().request_repaint();
        }
        if let Some(title) = new_title {
            self.set_property(&rel, "title", &crate::properties::Value::Text(title));
        }
        if let Some(name) = rename_to {
            if let Err(e) = self.start_rename(&rel, &name) {
                self.toast(e);
                if let Some(t) = self.tabbar.tabs.get_mut(active) {
                    t.title_for = None;
                }
            }
        }
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            let small = |t: String| egui::RichText::new(t).size(11.5).color(theme::palette().muted);
            // the keys of a sequence that waits for its next key (KEY-009)
            if let Some((keys, left)) = self.keymap.pending_text(ui.input(|i| i.time)) {
                ui.label(egui::RichText::new(keys).size(11.5).monospace().color(theme::palette().accent));
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
            }
            // vim-lite mode (or the command being typed) of the open note
            if let Some(status) = self.tabbar.tabs.get(self.tabbar.active).and_then(|t| t.editor.vim_status()) {
                ui.label(egui::RichText::new(status).size(11.5).monospace().color(theme::palette().accent));
            }
            // the focus timer, while it runs or is paused (FOCUS-008)
            self.focus_status(ui);
            if let (Some(rel), Some(v)) = (self.current_path(), self.vault.as_ref()) {
                if let Some(doc) = self.notes.get(&rel) {
                    // what settled, not the key just typed (PERF-062)
                    let settled = self.side.settle.text_of(&rel).cloned();
                    let epoch = settled.as_ref().map(|_| self.side.settle.epoch());
                    let (chars, words) = self.status.counts(&rel, epoch, settled.as_deref().unwrap_or(&doc.text));
                    ui.label(small(format!("{chars} characters")));
                    ui.label(small(format!("{words} words")));
                    let bl = self.vault_cache.backlinks(v, &rel).len();
                    ui.label(small(format!("{bl} backlink{}", if bl == 1 { "" } else { "s" })));
                    if doc.unreadable.is_some() {
                        ui.label(egui::RichText::new("Read-only: could not be read").size(11.5).color(theme::palette().link_missing));
                    } else if let (true, Some(e)) = (doc.dirty, &doc.save_error) {
                        ui.label(egui::RichText::new("Not saved").size(11.5).color(theme::palette().link_missing)).on_hover_text(e);
                    } else {
                        ui.label(small(if doc.dirty { "Saving…".to_string() } else { "Saved".to_string() }));
                    }
                } else if let Some(d) = self.drawings.get(&rel) {
                    ui.label(small(format!("{} elements", d.scene.live().count())));
                    if let (true, Some(e)) = (d.dirty, &d.save_error) {
                        ui.label(egui::RichText::new("Not saved").size(11.5).color(theme::palette().link_missing)).on_hover_text(e);
                    } else {
                        ui.label(small(if d.dirty { "Saving…".to_string() } else { "Saved".to_string() }));
                    }
                } else if let Some(d) = self.text_tabs.get(&rel).and_then(|t| t.doc.as_ref()) {
                    // a text file whose save failed says so with the reason, as a note does (DATA-009)
                    if let (true, Some(e)) = (d.dirty, &d.save_error) {
                        ui.label(egui::RichText::new("Not saved").size(11.5).color(theme::palette().link_missing)).on_hover_text(e);
                    } else {
                        ui.label(small(if d.dirty { "Saving…".to_string() } else { "Saved".to_string() }));
                    }
                }
            }
            if let Some(v) = self.vault.as_ref() {
                let current = self.current_path();
                let open = self.vault_cache.open_tasks(v, current.as_deref(), self.side.settle.epoch());
                ui.label(small(format!("{open} open tasks")));
            }
            if let Some(t) = self.mail.status(&self.cfg) {
                ui.label(small(t));
            }
            if self.remote.mcp_clients() > 0 {
                ui.label(egui::RichText::new("● AI tool connected").size(11.5).color(theme::palette().accent)).on_hover_text("An AI tool uses Shale through `shale mcp`. Tools that change things ask you first (Settings → Vault).");
            }
            if self.cfg.troubleshoot.input_log {
                ui.label(egui::RichText::new("● recording keys").size(11.5).color(theme::palette().link_missing)).on_hover_text(crate::config::input_log_path().to_string_lossy());
            }
            ui.label(small(format!("Shale {} · build {}", env!("CARGO_PKG_VERSION"), crate::config::build_stamp())));
            self.held_sign(ui);
            self.notify_bell(ui);
        });
    }

    /// Text from an earlier run that could not be saved and was put aside (DATA-011): stays until
    /// it is dismissed.
    pub fn paint_recovery_notice(&mut self, ui: &mut Ui) {
        let Some(first) = self.recovery.notice.last().cloned() else { return };
        let mut dismissed = false;
        crate::notice_stack::notice(&ui.ctx().clone(), "recovery", crate::notice_stack::Look::Error, |ui| {
            ui.label(egui::RichText::new("Some changes could not be saved when Shale was closed last time. They were put aside so nothing is lost.").color(theme::palette().text));
            ui.horizontal(|ui| {
                if ui.link("Open the folder").clicked() {
                    if let Err(e) = crate::opener::open_recovery_folder(&first, &self.recovery.root) {
                        self.toast(e);
                    }
                }
                if ui.link("Dismiss").clicked() {
                    dismissed = true;
                }
            });
        });
        if dismissed {
            crate::recovery::dismiss(&self.recovery.notice);
            self.recovery.notice.clear();
        }
    }
}

/// Expand a leading `~` to the home folder.
pub fn shellexpand(p: &str) -> String {
    let p = p.trim();
    if let Some(rest) = p.strip_prefix('~') {
        if let Some(h) = crate::userdirs::home_dir() {
            return format!("{}{}", h.to_string_lossy(), rest);
        }
    }
    p.to_string()
}

pub fn _unused(_: &markdown::LinkSpan) {}

/// The first width and the limits of the left and of the right sidebar, in points (LAY-018).
const LEFT_WIDTH: f32 = 260.0;
const LEFT_RANGE: std::ops::RangeInclusive<f32> = 170.0..=520.0;
const RIGHT_WIDTH: f32 = 290.0;
const RIGHT_RANGE: std::ops::RangeInclusive<f32> = 200.0..=560.0;

/// The part of a pane (`full`, as the pane's Ui was given before anything was drawn in it) that is below what is drawn so far
/// (its tab bar and header), up to the pane's own edges (#1298). The Ui's own `max_rect` is not that: egui widens it to
/// every widget that is laid out wider than the pane, and a view that takes its width from it wraps at the wider width and
/// is cut by the clip rect.
pub(crate) fn body_rect(ui: &Ui, full: Rect) -> Rect {
    let top = ui.available_rect_before_wrap().min.y.clamp(full.min.y, full.max.y);
    Rect::from_min_max(Pos2::new(full.min.x, top), full.max)
}

/// The title field of a tab shows the title of the note of the tab; its id. Another note: what the field would undo to is the title of the one before,
/// so it is dropped (EDIT-511). A title that changed by other means (an undo, a redo, a reload): the field follows unless it has the keyboard
/// (VAULT-052, #895).
fn title_follows(ctx: &egui::Context, tab: &mut crate::app::Tab, rel: &Path, title: &str) -> egui::Id {
    let id = egui::Id::unique(("title", tab.id));
    if tab.title_for.as_deref() != Some(rel) {
        tab.title_for = Some(rel.to_path_buf());
        tab.title_buf = title.to_string();
        tab.title_shown = title.to_string();
        crate::field_select::forget_undo(ctx, id);
    }
    if tab.title_shown != title {
        if !ctx.memory(|m| m.has_focus(id)) {
            tab.title_buf = title.to_string();
        }
        tab.title_shown = title.to_string();
    }
    id
}

/// Draw `add` in a Ui that is exactly `body` and clipped to it (see [`body_rect`]); the pane's Ui takes the room.
pub(crate) fn in_rect<R>(ui: &mut Ui, body: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)));
    child.set_clip_rect(body.intersect(ui.clip_rect()));
    let r = add(&mut child);
    ui.allocate_rect(body, Sense::hover());
    r
}

/// The width a sidebar starts with: the stored one, within its limits, else the default (LAY-018).
fn sidebar_width(stored: Option<u32>, default: f32, range: std::ops::RangeInclusive<f32>) -> f32 {
    stored.map_or(default, |w| w as f32).clamp(*range.start(), *range.end())
}

/// The note's own aids of the editor, set each frame: the thesis view, and for a template note the `{{` list and the keys of its `template:`
/// block, which also marks what is no placeholder (#1207), and for every note the lists of its front matter (#1295).
fn note_aids(editor: &mut crate::editor::NoteEditor, thesis: &std::sync::Arc<crate::thesis::View>, rel: &std::path::Path, root: &std::path::Path, front: &crate::front_assist::Hub) {
    editor.thesis = thesis.clone();
    editor.assist.template.set(crate::templates::is_template_note(rel).then_some(root), crate::templates::aid);
    editor.assist.front.set_with(Some(&root.join(rel)), || front.aid(root, rel));
}

/// A note that could not be read is never shown as an empty note that the next keystroke would save over the file (DATA-008).
/// The last text of the buffer (`kept`) stays visible, read-only and selectable for copying; it is never saved or indexed (#1487).
fn unreadable_note(ui: &mut Ui, why: &str, mut kept: Option<&str>) {
    ui.label(egui::RichText::new(format!("This note could not be read ({why}). It is shown read-only, and Shale will not change the file.")).color(theme::palette().link_missing));
    if let Some(kept) = &mut kept {
        ui.add_space(8.0);
        ui.label("The text this note had when it was last read:");
        ui.add(egui::TextEdit::multiline(kept).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: LAY-018
    #[test]
    fn lay_018_a_stored_width_is_clamped_to_the_range_of_its_sidebar() {
        assert_eq!(sidebar_width(None, LEFT_WIDTH, LEFT_RANGE), 260.0);
        assert_eq!(sidebar_width(Some(333), LEFT_WIDTH, LEFT_RANGE), 333.0);
        assert_eq!(sidebar_width(Some(5), LEFT_WIDTH, LEFT_RANGE), 170.0);
        assert_eq!(sidebar_width(Some(4000), LEFT_WIDTH, LEFT_RANGE), 520.0);
        assert_eq!(sidebar_width(Some(5), RIGHT_WIDTH, RIGHT_RANGE), 200.0);
        assert_eq!(sidebar_width(Some(4000), RIGHT_WIDTH, RIGHT_RANGE), 560.0);
    }
}
