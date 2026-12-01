//! From the crate's layout to the paint list (MERM-023). This is the part the crate keeps in its private SVG code and
//! Shale writes again: the node shapes, the rounded corners of the edges, the arrowheads and decorations, the class and
//! ER compartments, the sequence frames and the pie sectors. It runs inside the layout helper (MERM-019), so only
//! plain data crosses the process boundary.

use super::paint::{arc_points, arrow_triangle, round_corners, Align, Item, PaintList, Rgba, Stroke};
use super::theme::css_color;
use mermaid_rs_renderer::layout::{DiagramData, EdgeLayout, Layout, NodeLayout, PieData, SequenceData, TextBlock};
use mermaid_rs_renderer::{DiagramKind, EdgeArrowhead, EdgeDecoration, EdgeStyle, NodeShape, Theme};

const CORNER: f32 = 8.0;

/// How a line of text is drawn.
#[derive(Clone, Copy)]
struct Style {
    size: f32,
    bold: bool,
    color: Rgba,
    align: Align,
    clip: Option<f32>,
}

impl Style {
    fn new(size: f32, color: Rgba) -> Style {
        Style { size, bold: false, color, align: Align::Center, clip: None }
    }

    fn bold(self) -> Style {
        Style { bold: true, ..self }
    }

    fn align(self, align: Align) -> Style {
        Style { align, ..self }
    }

    fn clip(self, clip: Option<f32>) -> Style {
        Style { clip, ..self }
    }
}

struct Build<'a> {
    theme: &'a Theme,
    kind: DiagramKind,
    items: Vec<Item>,
}

/// The paint list of `layout`, drawn with the colours of `theme`.
pub fn paint_list(layout: &Layout, theme: &Theme) -> PaintList {
    let mut b = Build { theme, kind: layout.kind, items: Vec::new() };
    match &layout.diagram {
        DiagramData::Pie(pie) => b.pie(pie),
        DiagramData::Sequence(seq) => b.sequence(layout, seq),
        DiagramData::Graph { .. } => b.graph(layout),
        _ => {}
    }
    PaintList { width: layout.width.max(1.0), height: layout.height.max(1.0), items: b.items }
}

fn pt(p: (f32, f32)) -> [f32; 2] {
    [p.0, p.1]
}

/// `"5 5"` or `"5,5"` as a dash pattern.
fn dash_of(text: &str) -> Option<[f32; 2]> {
    let mut n = text.split([' ', ',']).filter(|s| !s.is_empty()).filter_map(|s| s.parse::<f32>().ok());
    let a = n.next()?;
    let b = n.next().unwrap_or(a);
    (a > 0.0).then_some([a, b])
}

impl Build<'_> {
    fn color(&self, text: &str) -> Option<Rgba> {
        css_color(text).filter(|c| c.alpha() > 0)
    }

    fn text_color(&self) -> Rgba {
        self.color(&self.theme.primary_text_color).unwrap_or(Rgba::opaque(0x20, 0x20, 0x20))
    }

    fn line_color(&self) -> Rgba {
        self.color(&self.theme.line_color).unwrap_or(Rgba::opaque(0x60, 0x60, 0x60))
    }

    fn stroke(&self, color: Rgba, width: f32, dash: Option<[f32; 2]>) -> Option<Stroke> {
        Some(Stroke { color, width, dash })
    }

    fn text(&mut self, x: f32, y: f32, text: &str, style: Style) {
        if text.trim().is_empty() {
            return;
        }
        let Style { size, bold, color, align, clip } = style;
        self.items.push(Item::Text { x, y, text: text.to_string(), size, bold, italic: false, mono: false, color, align, clip });
    }

    /// The lines of `block` centred on (`cx`, `cy`).
    fn block(&mut self, block: &TextBlock, cx: f32, cy: f32, size: f32, color: Rgba, clip: Option<f32>) {
        let n = block.lines.len().max(1) as f32;
        let lh = if block.height > 0.0 { block.height / n } else { size * 1.4 };
        let top = cy - lh * n / 2.0 + lh / 2.0;
        for (i, line) in block.lines.iter().enumerate() {
            self.text(cx, top + lh * i as f32, line, Style::new(size, color).clip(clip));
        }
    }

    fn graph(&mut self, layout: &Layout) {
        let size = self.theme.font_size;
        // the biggest subgraph first, so a nested one is drawn over its parent
        let mut subs: Vec<&mermaid_rs_renderer::layout::SubgraphLayout> = layout.subgraphs.iter().collect();
        subs.sort_by(|a, b| (b.width * b.height).total_cmp(&(a.width * a.height)));
        for s in subs {
            let fill = s.style.fill.as_deref().and_then(|c| self.color(c)).or_else(|| self.color(&self.theme.cluster_background));
            let line = s.style.stroke.as_deref().and_then(|c| self.color(c)).unwrap_or_else(|| self.color(&self.theme.cluster_border).unwrap_or(self.line_color()));
            let stroke = self.stroke(line, s.style.stroke_width.unwrap_or(1.0), s.style.stroke_dasharray.as_deref().and_then(dash_of));
            self.items.push(Item::Rect { x: s.x, y: s.y, w: s.width, h: s.height, radius: 4.0, fill, stroke });
            let color = s.style.text_color.as_deref().and_then(|c| self.color(c)).unwrap_or_else(|| self.text_color());
            let cy = s.y + s.label_block.height.max(size) / 2.0 + 6.0;
            self.block(&s.label_block, s.x + s.width / 2.0, cy, size, color, Some(s.width - 8.0));
        }
        for e in &layout.edges {
            self.edge_line(e);
        }
        for n in layout.nodes.values().filter(|n| !n.hidden) {
            self.node(n);
        }
        for e in &layout.edges {
            self.edge_ends(e);
        }
        for e in &layout.edges {
            self.edge_labels(e);
        }
        if let DiagramData::Graph { state_notes } = &layout.diagram {
            for n in state_notes {
                self.note(n.x, n.y, n.width, n.height, &n.label);
            }
        }
    }

    fn edge_width(e: &EdgeLayout) -> f32 {
        e.override_style.stroke_width.unwrap_or(match e.style {
            EdgeStyle::Thick => 3.0,
            _ => 1.5,
        })
    }

    fn edge_stroke(&self, e: &EdgeLayout) -> Stroke {
        let color = e.override_style.stroke.as_deref().and_then(|c| self.color(c)).unwrap_or_else(|| self.line_color());
        let dash = match e.override_style.dasharray.as_deref().and_then(dash_of) {
            Some(d) => Some(d),
            None if e.style == EdgeStyle::Dotted => Some([4.0, 4.0]),
            None => None,
        };
        Stroke { color, width: Self::edge_width(e), dash }
    }

    fn edge_line(&mut self, e: &EdgeLayout) {
        if e.points.len() < 2 {
            return;
        }
        let points: Vec<[f32; 2]> = e.points.iter().copied().map(pt).collect();
        let stroke = self.edge_stroke(e);
        self.items.push(Item::Line { points: round_corners(&points, CORNER), stroke });
    }

    /// The unit vector that points from the inside of the edge to its end (`at_start` false) or start.
    fn end_direction(e: &EdgeLayout, at_start: bool) -> Option<([f32; 2], [f32; 2])> {
        let pts: Vec<[f32; 2]> = e.points.iter().copied().map(pt).collect();
        let (tip, from) = if at_start {
            let tip = *pts.first()?;
            (tip, *pts.iter().find(|p| (p[0] - tip[0]).abs() + (p[1] - tip[1]).abs() > 0.5)?)
        } else {
            let tip = *pts.last()?;
            (tip, *pts.iter().rev().find(|p| (p[0] - tip[0]).abs() + (p[1] - tip[1]).abs() > 0.5)?)
        };
        Some((from, tip))
    }

    fn edge_ends(&mut self, e: &EdgeLayout) {
        let stroke = self.edge_stroke(e);
        let solid = Stroke { dash: None, ..stroke };
        for at_start in [true, false] {
            let (arrow, kind, deco) = if at_start { (e.arrow_start, e.arrow_start_kind, e.start_decoration) } else { (e.arrow_end, e.arrow_end_kind, e.end_decoration) };
            let Some((from, tip)) = Self::end_direction(e, at_start) else { continue };
            if arrow {
                self.arrowhead(from, tip, kind, solid);
            }
            if let Some(d) = deco {
                self.decoration(from, tip, d, solid);
            }
        }
    }

    fn arrowhead(&mut self, from: [f32; 2], tip: [f32; 2], kind: Option<EdgeArrowhead>, stroke: Stroke) {
        let w = stroke.width;
        match kind {
            Some(EdgeArrowhead::OpenTriangle) => {
                let fill = self.color(&self.theme.background);
                let points = arrow_triangle(from, tip, 14.0, 12.0);
                self.items.push(Item::Polygon { points, fill, stroke: Some(Stroke { width: 1.2, ..stroke }) });
            }
            Some(EdgeArrowhead::ClassDependency) => {
                let len = 10.0;
                let tri = arrow_triangle(from, tip, len, 9.0);
                // the open arrow of a dependency: two wings that meet at the tip
                self.items.push(Item::Line { points: vec![tri[1], tri[0], tri[2]], stroke: Stroke { width: 1.3, ..stroke } });
            }
            None => {
                let len = (w * 1.5 + 6.5).clamp(8.0, 13.0);
                let points = arrow_triangle(from, tip, len, len * 0.9);
                self.items.push(Item::Polygon { points, fill: Some(stroke.color), stroke: Some(Stroke { width: 1.0, ..stroke }) });
            }
        }
    }

    /// A decoration at the end `tip` of an edge that comes from `from`. The frame has `x` along the edge, away from the
    /// node, and `y` across it.
    fn decoration(&mut self, from: [f32; 2], tip: [f32; 2], d: EdgeDecoration, stroke: Stroke) {
        let (dx, dy) = (from[0] - tip[0], from[1] - tip[1]);
        let l = (dx * dx + dy * dy).sqrt().max(1e-6);
        let (ux, uy) = (dx / l, dy / l);
        let at = |x: f32, y: f32| [tip[0] + ux * x - uy * y, tip[1] + uy * x + ux * y];
        let line = |a: [f32; 2], b: [f32; 2]| Item::Line { points: vec![a, b], stroke };
        let bg = self.color(&self.theme.background);
        let circle = |x: f32, r: f32, fill: Option<Rgba>| {
            let c = at(x, 0.0);
            Item::Ellipse { cx: c[0], cy: c[1], rx: r, ry: r, fill, stroke: Some(stroke) }
        };
        match d {
            EdgeDecoration::Circle => self.items.push(circle(5.0, 5.0, None)),
            EdgeDecoration::Cross => {
                self.items.push(line(at(0.0, -5.0), at(10.0, 5.0)));
                self.items.push(line(at(0.0, 5.0), at(10.0, -5.0)));
            }
            EdgeDecoration::Diamond | EdgeDecoration::DiamondFilled => {
                let fill = if d == EdgeDecoration::DiamondFilled { Some(stroke.color) } else { bg };
                self.items.push(Item::Polygon { points: vec![at(0.0, 0.0), at(9.0, 6.0), at(18.0, 0.0), at(9.0, -6.0)], fill, stroke: Some(stroke) });
            }
            EdgeDecoration::CrowsFootOne => {
                self.items.push(line(at(5.0, -6.0), at(5.0, 6.0)));
                self.items.push(line(at(10.0, -6.0), at(10.0, 6.0)));
            }
            EdgeDecoration::CrowsFootZeroOne => {
                self.items.push(line(at(5.0, -6.0), at(5.0, 6.0)));
                self.items.push(circle(14.0, 4.0, bg));
            }
            EdgeDecoration::CrowsFootMany => {
                self.items.push(line(at(12.0, -6.0), at(12.0, 6.0)));
                self.items.push(line(at(0.0, -6.0), at(12.0, 0.0)));
                self.items.push(line(at(0.0, 6.0), at(12.0, 0.0)));
            }
            EdgeDecoration::CrowsFootZeroMany => {
                self.items.push(line(at(0.0, -6.0), at(10.0, 0.0)));
                self.items.push(line(at(0.0, 6.0), at(10.0, 0.0)));
                self.items.push(circle(15.0, 4.0, bg));
            }
        }
    }

    fn label_bg(&self) -> Option<Rgba> {
        self.color(&self.theme.edge_label_background).or_else(|| self.color(&self.theme.background))
    }

    fn edge_labels(&mut self, e: &EdgeLayout) {
        let size = self.theme.font_size;
        let color = e.override_style.label_color.as_deref().and_then(|c| self.color(c)).unwrap_or_else(|| self.text_color());
        let bg = self.label_bg();
        for (label, anchor) in [(&e.label, e.label_anchor), (&e.start_label, e.start_label_anchor), (&e.end_label, e.end_label_anchor)] {
            let (Some(label), Some((x, y))) = (label, anchor) else { continue };
            let (w, h) = (label.width + 8.0, label.height + 4.0);
            self.items.push(Item::Rect { x: x - w / 2.0, y: y - h / 2.0, w, h, radius: 2.0, fill: bg, stroke: None });
            self.block(label, x, y, size, color, Some(label.width + 6.0));
        }
    }

    fn note(&mut self, x: f32, y: f32, w: f32, h: f32, label: &TextBlock) {
        let fill = self.color(&self.theme.sequence_note_fill);
        let line = self.color(&self.theme.sequence_note_border).unwrap_or(self.line_color());
        let fold = (self.theme.font_size * 0.8).max(8.0).min(w.min(h) * 0.3);
        let stroke = self.stroke(line, 1.1, None);
        self.items.push(Item::Polygon { points: vec![[x, y], [x + w - fold, y], [x + w, y + fold], [x + w, y + h], [x, y + h]], fill, stroke });
        self.items.push(Item::Line { points: vec![[x + w - fold, y], [x + w - fold, y + fold], [x + w, y + fold]], stroke: Stroke { color: line, width: 1.0, dash: None } });
        let color = self.text_color();
        self.block(label, x + w / 2.0, y + h / 2.0, self.theme.font_size, color, Some(w - 6.0));
    }

    fn node(&mut self, n: &NodeLayout) {
        let (x, y, w, h) = (n.x, n.y, n.width, n.height);
        let fill = n.style.fill.as_deref().map_or_else(|| self.color(&self.theme.primary_color), |c| self.color(c));
        let line = n.style.stroke.as_deref().and_then(|c| self.color(c)).unwrap_or_else(|| self.color(&self.theme.primary_border_color).unwrap_or(self.line_color()));
        let sw = n.style.stroke_width.unwrap_or(1.0);
        let dash = n.style.stroke_dasharray.as_deref().and_then(dash_of);
        let stroke = self.stroke(line, sw, dash);
        let solid = Stroke { color: line, width: sw, dash: None };
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        // a fill of the block's own (`classDef`, `style`) may not suit the theme's text colour: dark text on a light fill, light on a dark one
        let own_fill = n.style.fill.as_deref().and_then(|c| self.color(c));
        let text_color = n.style.text_color.as_deref().and_then(|c| self.color(c)).unwrap_or_else(|| match own_fill {
            Some(f) if f.luma() > 0.6 => Rgba::opaque(0x1f, 0x23, 0x28),
            Some(f) if f.luma() < 0.4 => Rgba::opaque(0xf2, 0xf2, 0xf2),
            _ => self.text_color(),
        });
        match n.shape {
            NodeShape::Rectangle | NodeShape::ActorBox => self.items.push(Item::Rect { x, y, w, h, radius: 3.0, fill, stroke }),
            NodeShape::ForkJoin => {
                let fill = Some(self.line_color());
                self.items.push(Item::Rect { x, y, w, h, radius: 2.0, fill, stroke: None });
                return;
            }
            NodeShape::RoundRect => self.items.push(Item::Rect { x, y, w, h, radius: 10.0, fill, stroke }),
            NodeShape::Stadium => self.items.push(Item::Rect { x, y, w, h, radius: h / 2.0, fill, stroke }),
            NodeShape::Diamond => self.items.push(Item::Polygon { points: vec![[cx, y], [x + w, cy], [cx, y + h], [x, cy]], fill, stroke }),
            NodeShape::Circle | NodeShape::DoubleCircle => {
                let r = w.min(h) / 2.0;
                let empty = n.label.lines.iter().all(|l| l.trim().is_empty());
                let start = n.id.starts_with("__start_");
                let end = n.id.starts_with("__end_");
                if start {
                    let c = Some(self.line_color());
                    self.items.push(Item::Ellipse { cx, cy, rx: r, ry: r, fill: c, stroke: None });
                    return;
                }
                if end {
                    let c = self.color(&self.theme.primary_border_color).or(Some(self.line_color()));
                    let bg = self.color(&self.theme.background);
                    self.items.push(Item::Ellipse { cx, cy, rx: r, ry: r, fill: bg, stroke: Some(Stroke { color: c.unwrap_or(line), width: 1.5, dash: None }) });
                    self.items.push(Item::Ellipse { cx, cy, rx: (r - 4.0).max(1.0), ry: (r - 4.0).max(1.0), fill: c, stroke: None });
                    return;
                }
                let fill = if empty { Some(self.text_color()) } else { fill };
                self.items.push(Item::Ellipse { cx, cy, rx: r, ry: r, fill, stroke });
                if n.shape == NodeShape::DoubleCircle && r > 4.0 {
                    self.items.push(Item::Ellipse { cx, cy, rx: r - 4.0, ry: r - 4.0, fill: None, stroke: Some(solid) });
                }
            }
            NodeShape::Cylinder => {
                let ry = (h * 0.12).clamp(6.0, 14.0);
                let rx = w / 2.0;
                self.items.push(Item::Rect { x, y: y + ry, w, h: (h - 2.0 * ry).max(0.0), radius: 0.0, fill, stroke: None });
                self.items.push(Item::Ellipse { cx, cy: y + ry, rx, ry, fill, stroke });
                self.items.push(Item::Line { points: vec![[x, y + ry], [x, y + h - ry]], stroke: solid });
                self.items.push(Item::Line { points: vec![[x + w, y + ry], [x + w, y + h - ry]], stroke: solid });
                let lower = arc_points(cx, y + h - ry, rx, ry, 0.0, std::f32::consts::PI, 16);
                self.items.push(Item::Line { points: lower, stroke: solid });
            }
            NodeShape::Subroutine => {
                self.items.push(Item::Rect { x, y, w, h, radius: 6.0, fill, stroke });
                let s = solid;
                self.items.push(Item::Line { points: vec![[x + 6.0, y + 2.0], [x + 6.0, y + h - 2.0]], stroke: s });
                self.items.push(Item::Line { points: vec![[x + w - 6.0, y + 2.0], [x + w - 6.0, y + h - 2.0]], stroke: s });
            }
            NodeShape::Hexagon => self.items.push(Item::Polygon { points: vec![[x + w * 0.25, y], [x + w * 0.75, y], [x + w, cy], [x + w * 0.75, y + h], [x + w * 0.25, y + h], [x, cy]], fill, stroke }),
            NodeShape::Parallelogram => {
                let o = w * 0.18;
                self.items.push(Item::Polygon { points: vec![[x + o, y], [x + w, y], [x + w - o, y + h], [x, y + h]], fill, stroke });
            }
            NodeShape::ParallelogramAlt => {
                let o = w * 0.18;
                self.items.push(Item::Polygon { points: vec![[x, y], [x + w - o, y], [x + w, y + h], [x + o, y + h]], fill, stroke });
            }
            NodeShape::Trapezoid => {
                let o = w * 0.18;
                self.items.push(Item::Polygon { points: vec![[x + o, y], [x + w - o, y], [x + w, y + h], [x, y + h]], fill, stroke });
            }
            NodeShape::TrapezoidAlt => {
                let o = w * 0.18;
                self.items.push(Item::Polygon { points: vec![[x, y], [x + w, y], [x + w - o, y + h], [x + o, y + h]], fill, stroke });
            }
            NodeShape::Asymmetric => {
                let s = w * 0.22;
                self.items.push(Item::Polygon { points: vec![[x, y], [x + w - s, y], [x + w, cy], [x + w - s, y + h], [x, y + h]], fill, stroke });
            }
            NodeShape::Text => {}
            _ => self.items.push(Item::Rect { x, y, w, h, radius: 3.0, fill, stroke }),
        }
        self.node_label(n, text_color, line);
    }

    /// The label of a node; a class or ER box with `---` lines has compartments (MERM-023).
    fn node_label(&mut self, n: &NodeLayout, color: Rgba, line: Rgba) {
        let size = self.theme.font_size;
        let compartments = matches!(self.kind, DiagramKind::Class | DiagramKind::Er) && n.label.lines.iter().any(|l| l.trim() == "---");
        if !compartments {
            self.block(&n.label, n.x + n.width / 2.0, n.y + n.height / 2.0, size, color, Some(n.width - 8.0));
            return;
        }
        let count = n.label.lines.len() as f32;
        let lh = if n.label.height > 0.0 { n.label.height / count } else { size * 1.5 };
        let top = n.y + n.height / 2.0 - lh * count / 2.0;
        let mut header = true;
        for (i, text) in n.label.lines.iter().enumerate() {
            let cy = top + lh * (i as f32 + 0.5);
            if text.trim() == "---" {
                header = false;
                self.items.push(Item::Line { points: vec![[n.x, cy], [n.x + n.width, cy]], stroke: Stroke { color: line, width: 1.0, dash: None } });
            } else if header {
                self.text(n.x + n.width / 2.0, cy, text.trim(), Style::new(size, color).bold().clip(Some(n.width - 8.0)));
            } else {
                self.text(n.x + 10.0, cy, text.trim(), Style::new(size, color).align(Align::Left).clip(Some(n.width - 16.0)));
            }
        }
    }

    fn pie(&mut self, pie: &PieData) {
        let t = self.theme;
        let (cx, cy) = pie.center;
        let r = pie.radius;
        let ink = self.color(&t.pie_stroke_color);
        let gap = ink.map(|c| Stroke { color: c, width: t.pie_stroke_width, dash: None });
        let total: f32 = pie.slices.iter().map(|s| s.value.max(0.0)).sum();
        for s in &pie.slices {
            let fill = self.color(&s.color);
            let span = (s.end_angle - s.start_angle).abs();
            if span >= std::f32::consts::TAU - 0.001 {
                self.items.push(Item::Ellipse { cx, cy, rx: r, ry: r, fill, stroke: gap });
            } else if span > 1e-4 {
                self.items.push(Item::Sector { cx, cy, r, start: s.start_angle, end: s.end_angle, fill, stroke: gap });
            }
        }
        let outline = self.color(&t.pie_outer_stroke_color).unwrap_or(self.line_color());
        self.items.push(Item::Ellipse { cx, cy, rx: r, ry: r, fill: None, stroke: Some(Stroke { color: outline, width: t.pie_outer_stroke_width.max(0.5), dash: None }) });
        let section = self.color(&t.pie_section_text_color).unwrap_or(self.text_color());
        for s in &pie.slices {
            let span = (s.end_angle - s.start_angle).abs();
            let percent = if total > 0.0 { s.value / total * 100.0 } else { 0.0 };
            if span <= 1e-4 || percent < 4.0 {
                continue;
            }
            let mid = (s.start_angle + s.end_angle) / 2.0;
            let rr = r * 0.65;
            self.text(cx + rr * mid.cos(), cy + rr * mid.sin(), &format!("{percent:.0}%"), Style::new(t.pie_section_text_size.min(t.font_size + 2.0), section));
        }
        let legend_color = self.color(&t.pie_legend_text_color).unwrap_or(self.text_color());
        for item in &pie.legend {
            let fill = self.color(&item.color);
            self.items.push(Item::Rect { x: item.x, y: item.y, w: item.marker_size, h: item.marker_size, radius: 0.0, fill, stroke: None });
            let ly = item.y + item.marker_size / 2.0;
            let size = t.pie_legend_text_size.min(t.font_size + 2.0);
            let n = item.label.lines.len().max(1) as f32;
            let lh = if item.label.height > 0.0 { item.label.height / n } else { size * 1.4 };
            for (i, line) in item.label.lines.iter().enumerate() {
                self.text(item.x + item.marker_size + 8.0, ly - lh * (n - 1.0) / 2.0 + lh * i as f32, line, Style::new(size, legend_color).align(Align::Left));
            }
        }
        if let Some(title) = &pie.title {
            let color = self.color(&t.pie_title_text_color).unwrap_or(self.text_color());
            let size = t.pie_title_text_size.min(t.font_size + 6.0);
            for (i, line) in title.text.lines.iter().enumerate() {
                self.text(title.x, title.y + size * 1.3 * i as f32, line, Style::new(size, color).bold());
            }
        }
    }

    fn sequence(&mut self, layout: &Layout, seq: &SequenceData) {
        let size = self.theme.font_size;
        let text = self.text_color();
        let line = self.line_color();
        let actor_line = self.color(&self.theme.sequence_actor_line).unwrap_or(line);
        for b in &seq.boxes {
            let fill = b.color.as_deref().and_then(|c| self.color(c)).or_else(|| self.color(&self.theme.cluster_background));
            self.items.push(Item::Rect { x: b.x, y: b.y, w: b.width, h: b.height, radius: 2.0, fill, stroke: None });
            if let Some(l) = &b.label {
                self.block(l, b.x + b.width / 2.0, b.y + l.height / 2.0 + 4.0, size, text, Some(b.width - 6.0));
            }
        }
        for f in &seq.frames {
            let s = Stroke { color: actor_line, width: 1.1, dash: None };
            self.items.push(Item::Rect { x: f.x, y: f.y, w: f.width, h: f.height, radius: 0.0, fill: None, stroke: Some(s) });
            for d in &f.dividers {
                self.items.push(Item::Line { points: vec![[f.x, *d], [f.x + f.width, *d]], stroke: Stroke { color: actor_line, width: 1.5, dash: Some([3.0, 3.0]) } });
            }
            let (bx, by, bw, bh) = f.label_box;
            let fill = self.color(&self.theme.primary_color);
            self.items.push(Item::Polygon { points: vec![[bx, by], [bx + bw, by], [bx + bw, by + bh * 0.65], [bx + bw * 0.8, by + bh], [bx, by + bh]], fill, stroke: Some(s) });
            self.block(&f.label.text, f.label.x, f.label.y, size, text, None);
            for l in &f.section_labels {
                self.block(&l.text, l.x, l.y, size, text, None);
            }
        }
        for l in &seq.lifelines {
            self.items.push(Item::Line { points: vec![[l.x, l.y1], [l.x, l.y2]], stroke: Stroke { color: actor_line, width: 0.8, dash: None } });
        }
        for a in &seq.activations {
            let fill = self.color(&self.theme.sequence_activation_fill);
            let line = self.color(&self.theme.sequence_activation_border).unwrap_or(line);
            self.items.push(Item::Rect { x: a.x, y: a.y, w: a.width, h: a.height, radius: 0.0, fill, stroke: Some(Stroke { color: line, width: 1.0, dash: None }) });
        }
        for n in &seq.notes {
            self.note(n.x, n.y, n.width, n.height, &n.label);
        }
        for e in &layout.edges {
            self.edge_line(e);
        }
        for n in layout.nodes.values().filter(|n| !n.hidden).chain(seq.footboxes.iter()) {
            self.node(n);
        }
        for e in &layout.edges {
            self.edge_ends(e);
        }
        for e in &layout.edges {
            self.sequence_label(e);
        }
        for n in &seq.numbers {
            let fill = Some(actor_line);
            self.items.push(Item::Ellipse { cx: n.x, cy: n.y, rx: 8.0, ry: 8.0, fill, stroke: None });
            self.text(n.x, n.y, &n.value.to_string(), Style::new(size - 3.0, Rgba::opaque(255, 255, 255)).bold());
        }
    }

    fn sequence_label(&mut self, e: &EdgeLayout) {
        let (Some(label), Some((x, y))) = (&e.label, e.label_anchor) else { return };
        let color = e.override_style.label_color.as_deref().and_then(|c| self.color(c)).unwrap_or_else(|| self.text_color());
        let size = self.theme.font_size;
        self.block(label, x, y, size, color, None);
    }
}

#[cfg(test)]
#[path = "build_tests.rs"]
mod tests;
