//! The points of the lines and arrows of a drawing, as the editor changes them (DRAW-066). The geometry is the canvas's
//! (`diagram_canvas::points`); here it is read from and written to an element. (A child module of `drawing`.)

use super::connect::{binding_of, is_closed_line, is_connector};
use super::{elbow, is_curved, turned_points, DrawingDoc, Element};
use crate::diagram_canvas::curve;
use crate::diagram_canvas::points::{LinePoints, PointEdit, Run, MOST_EDITED};
use crate::i18n::tr;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Two places of a point that differ by less than this are the same one, as far as the screen's numbers can tell.
const SAME_PLACE: f64 = 1e-3;

/// The line of `e` with the turn worked into its points.
fn run_of(e: &Element) -> Run {
    let mut run = Run { origin: [e.x, e.y], points: e.points.clone() };
    if e.angle != 0.0 {
        let c = e.bounds().center();
        run.turned(e.angle, [c.x as f64, c.y as f64]);
    }
    run
}

fn write(e: &mut Element, run: Run) {
    [e.width, e.height] = run.extent();
    [e.x, e.y] = run.origin;
    e.points = run.points;
    e.angle = 0.0;
}

/// Work the turn of a line into its points, so that they are where they are drawn.
pub(super) fn bake_turn(e: &mut Element) {
    if e.angle != 0.0 && !elbow::is_elbow(e) {
        let run = run_of(e);
        write(e, run);
    }
}

/// Whether both lines are painted in the same places, apart from what the screen's numbers lose.
fn same_line(a: &Element, b: &Element) -> bool {
    let near = |p: f64, q: f64| (p - q).abs() <= SAME_PLACE;
    let (a, b) = (run_of(a), run_of(b));
    a.points.len() == b.points.len() && a.points.iter().zip(&b.points).all(|(p, q)| near(a.origin[0] + p[0], b.origin[0] + q[0]) && near(a.origin[1] + p[1], b.origin[1] + q[1]))
}

impl DrawingDoc {
    /// The line `id`, if its points can be edited.
    fn editable(&self, id: &str) -> Option<&Element> {
        if self.read_only.is_some() {
            return None;
        }
        let e = self.scene.shown().find(|e| e.id == id && is_connector(e))?;
        // the line of a heading is a part of its device (DRAW-055)
        let fixed = !self.split_fixed(std::slice::from_ref(&e.id)).1.is_empty();
        ((2..=MOST_EDITED).contains(&e.points.len()) && !elbow::is_elbow(e) && !fixed).then_some(e)
    }

    pub(super) fn points_of(&self, id: &str) -> Option<LinePoints> {
        let e = self.editable(id)?;
        let points = turned_points(e);
        Some(LinePoints { middles: curve::middles(&points, is_curved(e)), closed: is_closed_line(e), points })
    }

    /// Change one point, within a step the editor has begun. False when nothing was changed.
    pub(super) fn change_point(&mut self, id: &str, edit: PointEdit) -> bool {
        let Some(e) = self.editable(id) else { return false };
        let (mut run, closed, n) = (run_of(e), is_closed_line(e), e.points.len());
        if !run.edit(edit, closed) {
            return false;
        }
        if let Some(e) = self.scene.elements.iter_mut().find(|e| e.id == id) {
            write(e, run);
        }
        // an end that is moved or taken away lets go of its shape
        let (PointEdit::Move(i, _) | PointEdit::Remove(i)) = edit else {
            self.lines_changed();
            return true;
        };
        for (at_end, key, start) in [(i == 0, "startBinding", true), (i + 1 == n, "endBinding", false)] {
            if at_end && !closed && self.scene.elements.iter().any(|e| e.id == id && binding_of(e, key).is_some()) {
                self.set_binding(id, start, None);
            }
        }
        self.lines_changed();
        true
    }

    /// A step that changed points ends: the line says so, or everything is as it was and there was no step.
    pub(super) fn close_point_step(&mut self, id: &str) {
        let Some(before) = self.history.last() else { return };
        let was = before.iter().find(|e| e.id == id);
        let unchanged = self.scene.elements.iter().find(|e| e.id == id).zip(was).is_some_and(|(now, was)| same_line(was, now));
        if unchanged {
            // all of the step, so also what letting go of an end took out of its shape
            self.scene.elements = before.clone();
            self.history.forget_if_unchanged(&self.scene.elements);
            self.follow.capture(&self.scene);
        } else {
            let mut ids = self.rebound();
            ids.push(id.to_string());
            self.touch_ids(&ids);
        }
        self.changed();
    }

    /// The elements whose `boundElements` are not what they were when the step began: they get a new version.
    pub(super) fn rebound(&self) -> Vec<String> {
        let Some(before) = self.history.last() else { return Vec::new() };
        let was: HashMap<&str, Option<&Value>> = before.iter().map(|e| (e.id.as_str(), e.extra.get("boundElements"))).collect();
        let now = self.scene.elements.iter().filter(|e| was.get(e.id.as_str()).is_some_and(|w| *w != e.extra.get("boundElements")));
        now.map(|e| e.id.clone()).collect()
    }

    /// The selected lines and arrows that are attached to a shape and have a bend.
    fn bent_selected(&self) -> Vec<String> {
        let selected: HashSet<&str> = self.ed.selection.iter().map(String::as_str).collect();
        let bent = |e: &&Element| {
            let attached = ["startBinding", "endBinding"].into_iter().any(|key| binding_of(e, key).is_some());
            selected.contains(e.id.as_str()) && e.points.len() > 2 && attached && !is_closed_line(e) && self.editable(&e.id).is_some()
        };
        self.scene.shown().filter(bent).map(|e| e.id.clone()).collect()
    }

    pub(super) fn no_bends_reason(&self) -> Option<String> {
        if self.read_only.is_some() {
            // a canvas file keeps no points of a line at all
            return Some(tr("draw-bends-canvas"));
        }
        self.bent_selected().is_empty().then(|| tr("draw-bends-none"))
    }

    /// "Remove bends": only the two ends stay, one step.
    pub(super) fn straighten_bends(&mut self) {
        let ids = self.bent_selected();
        if ids.is_empty() {
            return;
        }
        self.snapshot();
        for e in self.scene.elements.iter_mut().filter(|e| ids.contains(&e.id)) {
            let mut run = run_of(e);
            let last = run.points[run.points.len() - 1];
            run.points = vec![run.points[0], last];
            write(e, run);
        }
        self.touch_ids(&ids);
        self.changed();
    }
}
