//! Auto arrange, spread out and pull together on a drawing (DRAW-004). The rules are those of [`crate::diagram_canvas::arrange`];
//! here it is said which elements make a node (a device of a shape set is one, DRAW-038), where the line ends would be with the
//! nodes moved, and the elements are moved and the bindings written. Devices are those [`board`] reads from the labels. (A child
//! module of `drawing`.)

use super::*;
use crate::diagram_canvas::arrange::{self as rules, Arranged, Drawn, Graph, LineEnd};
use crate::diagram_canvas::layout::SpreadOutcome;
use crate::diagram_canvas::rect_within_reach;
use std::collections::{HashMap, HashSet};

/// A shape a line is bound to, as it is: kind, box, and for a port where its line ends and the box of its device's body.
type Seen = (String, Rect, Option<(Pos2, Rect)>);

fn line_end((kind, rect, port): &Seen) -> LineEnd<'_> {
    match *port {
        Some((at, body)) => LineEnd::Port { at, body },
        None => LineEnd::Shape { kind, rect: *rect },
    }
}

/// What is arranged.
struct Plan {
    /// (kind, box) of every node
    nodes: Vec<(String, Rect)>,
    /// the elements of every node: one shape, or all of a device
    members: Vec<Vec<String>>,
    /// the box of the body, for a node that is a device
    bodies: Vec<Option<Rect>>,
    /// pairs of nodes with a line between them, and that line with the elements its ends are bound to
    edges: Vec<(usize, usize)>,
    lines: Vec<(String, [String; 2])>,
    /// the elements of the ports by their numbers, the numbers of every node, and those each line is bound to
    port_ids: Vec<String>,
    ports: Vec<Vec<usize>>,
    on: Vec<[Option<usize>; 2]>,
}

impl Plan {
    fn graph(&self) -> Graph<'_> {
        Graph { nodes: &self.nodes, bodies: &self.bodies, ports: &self.ports, edges: &self.edges, on: &self.on }
    }

    /// Numbers the ports of the nodes; `ports` are the elements that are ports.
    fn number_ports<T>(&mut self, ports: &HashMap<String, T>) {
        for members in &self.members {
            let first = self.port_ids.len();
            self.port_ids.extend(members.iter().filter(|id| ports.contains_key(*id)).cloned());
            self.ports.push((first..self.port_ids.len()).collect());
        }
    }

    fn push(&mut self, kind: &str, rect: Rect, members: Vec<String>, body: Option<Rect>) {
        self.nodes.push((kind.to_string(), rect));
        self.members.push(members);
        self.bodies.push(body);
    }
}

/// The nodes of all the drawing: every shape that takes a connection, and every device as one.
fn nodes(scene: &Scene, found: &document::Known) -> Plan {
    let group_of: HashMap<&str, usize> = found.parts.iter().enumerate().map(|(i, p)| (p.group.as_str(), i)).collect();
    let mut members: Vec<Vec<&Element>> = vec![Vec::new(); found.parts.len()];
    let mut plain = Vec::new();
    for e in scene.shown() {
        let groups = e.extra.get("groupIds").and_then(Value::as_array);
        match groups.and_then(|g| g.iter().filter_map(Value::as_str).find_map(|g| group_of.get(g))) {
            Some(&device) => members[device].push(e),
            None if is_bindable(e) => plain.push(e),
            None => {}
        }
    }
    let mut plan = Plan { nodes: vec![], members: vec![], bodies: vec![], edges: vec![], lines: vec![], port_ids: vec![], ports: vec![], on: vec![] };
    for e in plain {
        plan.push(&e.kind, e.bounds(), vec![e.id.clone()], None);
    }
    for (device, parts) in found.board.pages[0].devices.iter().zip(members) {
        let body = parts.iter().find(|e| e.id == device.handle.raw()).map(|e| e.bounds());
        let Some(all) = parts.iter().map(|e| e.bounds()).reduce(|a, b| a.union(b)) else { continue };
        plan.push("rectangle", all, parts.iter().map(|e| e.id.clone()).collect(), body);
    }
    plan
}

impl DrawingDoc {
    /// The shapes to arrange (the selected ones, or all; any part selected counts its device) and the connections between them.
    fn layout_input(&self) -> Plan {
        let mut plan = nodes(&self.scene, self.reading());
        let selected: Vec<bool> = plan.members.iter().map(|m| m.iter().any(|id| self.ed.selection.contains(id))).collect();
        if selected.iter().filter(|s| **s).count() >= 2 {
            let mut keep = selected.iter();
            plan.nodes.retain(|_| keep.next() == Some(&true));
            let mut keep = selected.iter();
            plan.members.retain(|_| keep.next() == Some(&true));
            let mut keep = selected.iter();
            plan.bodies.retain(|_| keep.next() == Some(&true));
        }
        plan.number_ports(&self.devices().ports);
        let numbers: HashMap<&str, usize> = plan.port_ids.iter().enumerate().map(|(n, id)| (id.as_str(), n)).collect();
        let index: HashMap<&str, usize> = plan.members.iter().enumerate().flat_map(|(i, m)| m.iter().map(move |id| (id.as_str(), i))).collect();
        for e in self.scene.shown().filter(|e| e.is_linear()) {
            let (Some((a, _)), Some((b, _))) = (binding_of(e, "startBinding"), binding_of(e, "endBinding")) else { continue };
            if let (Some(&ia), Some(&ib)) = (index.get(a.as_str()), index.get(b.as_str())) {
                if ia != ib {
                    plan.edges.push((ia, ib));
                    plan.on.push([&a, &b].map(|id| numbers.get(id.as_str()).copied()));
                    plan.lines.push((e.id.clone(), [a, b]));
                }
            }
        }
        plan
    }

    /// Whether only parts of a device are selected, which arranges nothing, not even the rest (DRAW-055); says so then. Beside
    /// anything else a part stands for its device (DRAW-038).
    fn only_fixed(&mut self) -> bool {
        let (free, fixed) = self.split_fixed(&self.ed.selection);
        let only = free.is_empty() && !fixed.is_empty();
        if only {
            self.say_fixed();
        }
        only
    }

    /// Move every node to its new rect.
    fn move_nodes(&mut self, plan: &Plan, rects: &[Rect]) {
        let mut moves: HashMap<&str, (usize, Vec2)> = HashMap::new();
        // a shape is never put out of reach (DRAW-047)
        for (i, ids) in plan.members.iter().enumerate().filter(|(i, _)| rect_within_reach(rects[*i])) {
            let by = rects[i].min - plan.nodes[i].1.min;
            moves.extend(ids.iter().map(|id| (id.as_str(), (i, by))));
        }
        // a line between two parts of one device goes along whole, its bends too
        let inside = |e: &Element| {
            let node = |key| binding_of(e, key).and_then(|b| moves.get(b.0.as_str()).copied()).filter(|m| plan.bodies[m.0].is_some());
            match (node("startBinding"), node("endBinding")) {
                (Some(a), Some(b)) if a.0 == b.0 && !moves.contains_key(e.id.as_str()) => Some((e.id.clone(), a.1)),
                _ => None,
            }
        };
        let lines: Vec<(String, Vec2)> = self.scene.shown().filter(|e| e.is_linear()).filter_map(inside).collect();
        for e in self.scene.elements.iter_mut().filter(|e| !e.is_deleted) {
            match moves.get(e.id.as_str()) {
                Some(&(i, _)) if plan.bodies[i].is_none() => (e.x, e.y) = (rects[i].min.x as f64, rects[i].min.y as f64),
                Some(&(_, by)) => (e.x, e.y) = (e.x + by.x as f64, e.y + by.y as f64),
                None => {
                    if let Some((_, by)) = lines.iter().find(|l| l.0 == e.id) {
                        (e.x, e.y) = (e.x + by.x as f64, e.y + by.y as f64);
                    }
                }
            }
        }
    }

    /// Move the nodes and pick the best anchors for their connections. An end on a port keeps its place on the port.
    fn apply_rects(&mut self, plan: &Plan, rects: &[Rect]) {
        self.move_nodes(plan, rects);
        self.forget_reading();
        let elbows: HashSet<String> = self.scene.elements.iter().filter(|e| elbow::is_elbow(e)).map(|e| e.id.clone()).collect();
        for (line, ids) in &plan.lines {
            // the sides an elbow arrow leaves and enters by are part of its route
            if elbows.contains(line) {
                continue;
            }
            let seen = |id: &str| -> Option<Seen> {
                let e = self.scene.shown().find(|e| e.id == id && is_bindable(e))?;
                let port = self.port_end(e).map(|p| p.1).zip(self.devices().ports.get(id).copied());
                Some((e.kind.clone(), e.bounds(), port))
            };
            let (Some(a), Some(b)) = (seen(&ids[0]), seen(&ids[1])) else { continue };
            let [start, end] = rules::anchors(line_end(&a), line_end(&b));
            if let Some(ratio) = start {
                self.set_binding(line, true, Some((ids[0].clone(), ratio)));
            }
            if let Some(ratio) = end {
                self.set_binding(line, false, Some((ids[1].clone(), ratio)));
            }
        }
        self.update_bindings();
    }

    /// Where the lines run and the ports are now.
    fn drawn(&self, plan: &Plan) -> Drawn {
        let lines = plan
            .lines
            .iter()
            .map(|(line, _)| {
                let e = self.scene.shown().find(|e| &e.id == line);
                let at = |p: Option<&[f64; 2]>| e.zip(p).map_or(Pos2::ZERO, |(e, p)| Pos2::new((e.x + p[0]) as f32, (e.y + p[1]) as f32));
                (at(e.and_then(|e| e.points.first())), at(e.and_then(|e| e.points.last())))
            })
            .collect();
        let ports = &self.devices().ports;
        let boxes: HashMap<&str, Rect> = self.scene.shown().filter(|e| ports.contains_key(&e.id)).map(|e| (e.id.as_str(), e.bounds())).collect();
        Drawn { lines, ports: plan.port_ids.iter().map(|id| boxes.get(id.as_str()).copied()).collect() }
    }

    /// Crossings and overlaps as the lines are drawn now, with the nodes at `rects`, and the lines' length.
    #[cfg(test)]
    fn measure(&self, plan: &Plan, rects: &[Rect]) -> (usize, f32) {
        rules::score(&plan.graph(), rects, &self.drawn(plan))
    }

    /// What [`Self::drawn`] would say after moving to `rects`, or says now for none; the drawing is left as it is.
    fn ends(&mut self, plan: &Plan, rects: Option<&[Rect]>) -> Drawn {
        let Some(rects) = rects else { return self.drawn(plan) };
        let saved = self.scene.elements.clone();
        self.follow.capture(&self.scene);
        self.apply_rects(plan, rects);
        let drawn = self.drawn(plan);
        self.scene.elements = saved;
        self.follow.clear();
        self.forget_reading();
        drawn
    }

    /// Move to `rects` as one undo step.
    fn commit_rects(&mut self, plan: &Plan, rects: &[Rect]) {
        self.snapshot();
        self.apply_rects(plan, rects);
        let ids: Vec<String> = plan.members.iter().flatten().cloned().collect();
        self.touch_ids(&ids);
        self.changed();
    }

    pub(super) fn auto_arrange(&mut self) {
        if self.only_fixed() {
            return;
        }
        let plan = self.layout_input();
        let arranged = rules::arrange(&plan.graph(), &mut |rects: Option<&[Rect]>| self.ends(&plan, rects));
        match arranged {
            Arranged::Nothing => self.ed.layout_msg = Some("Nothing to arrange: add at least two shapes".into()),
            Arranged::Kept(crossings) => self.keep_layout(crossings),
            Arranged::Moved { rects, before, after, sweeps } => {
                self.commit_rects(&plan, &rects);
                self.arranged(plan.nodes.len(), (before, after), sweeps);
            }
        }
    }

    fn keep_layout(&mut self, crossings: usize) {
        self.ed.layout_msg = Some(format!("Kept the current layout: it has fewer crossings ({crossings}) than any arrangement found"));
    }

    fn arranged(&mut self, shapes: usize, (before, after): (usize, usize), sweeps: usize) {
        self.ed.layout_msg = Some(format!("Arranged {shapes} shapes · crossing connections {before} → {after} · stopped after {sweeps} step{}", if sweeps == 1 { "" } else { "s" }));
    }

    pub(super) fn spread_shapes(&mut self, factor: f32) {
        if self.only_fixed() {
            return;
        }
        let plan = self.layout_input();
        let spread = rules::spread(&plan.graph(), factor, &mut |rects: Option<&[Rect]>| self.ends(&plan, rects));
        match spread {
            SpreadOutcome::Moved(rects, f) => {
                self.commit_rects(&plan, &rects);
                let pct = ((f - 1.0) * 100.0).round();
                self.ed.layout_msg = Some(if (f - factor).abs() < 1e-3 {
                    format!("{} {} shapes by {:.0}%", if factor > 1.0 { "Spread" } else { "Pulled together" }, plan.nodes.len(), pct.abs())
                } else {
                    format!("Moved only {:.0}% so shapes don't overlap and connections don't cross", pct.abs())
                });
            }
            SpreadOutcome::Blocked(msg) => self.ed.layout_msg = Some(msg.into()),
        }
    }
}

#[cfg(test)]
#[path = "arrange_tests.rs"]
mod tests;
