//! The graph by keyboard (LINK-089, UX-002): while its picture has the keyboard, one node has a ring with its name. The
//! arrows move the ring, Tab walks, Enter opens, the menu key opens the node's menu, and the view pans and zooms.

use super::{tags, Cam, GraphClick, GraphView};
use crate::keys::{Action, Keymap};
use crate::ring::{nearest_towards, walk_order};
use crate::theme;
use eframe::egui::{self, Align2, Key, Modifiers, Painter, Rect, Response, Stroke, Ui, Vec2};

/// How far one Shift+arrow moves the view, in screen points.
const PAN_STEP: f32 = 40.0;
/// How much one press of + or - zooms.
const ZOOM_STEP: f32 = 1.2;
/// A ringed node this close to the edge is brought to the middle.
const EDGE: f32 = 30.0;

const ARROWS: [(Key, Vec2); 4] = [(Key::ArrowLeft, Vec2::new(-1.0, 0.0)), (Key::ArrowRight, Vec2::new(1.0, 0.0)), (Key::ArrowUp, Vec2::new(0.0, -1.0)), (Key::ArrowDown, Vec2::new(0.0, 1.0))];

/// Where the keyboard is in a graph.
#[derive(Default)]
pub(super) struct Cursor {
    ring: Option<Ring>,
    /// the order Tab walks, by key: worked out at the first Tab after the ring was moved another way
    walk: Vec<String>,
    /// the picture takes the keyboard in its next frame
    pub take: bool,
    /// the widget that is the picture
    picture: Option<egui::Id>,
    /// how often the ringed node was searched among all nodes (the tests count it)
    #[cfg(test)]
    pub searches: usize,
}

/// The ringed node: it is the node with this key, wherever the layout moves it; `at` is where it was in the list last.
struct Ring {
    key: String,
    at: usize,
}

/// What the keys of a frame ask of the ring.
enum Press {
    Arrow(Vec2),
    Tab(isize),
    Open,
    Drop,
}

impl GraphView {
    /// The picture takes the keyboard when it is next drawn.
    pub(crate) fn take_keyboard(&mut self) {
        self.cursor.take = true;
    }

    /// Whether the picture has the keyboard: the keys of the main views (Space f f) work then too (KEY-041).
    pub(crate) fn has_keyboard(&self, ctx: &egui::Context) -> bool {
        self.cursor.picture.is_some_and(|id| ctx.memory(|m| m.has_focus(id)))
    }

    /// The index of the ringed node. A search over the nodes only when the list was made again.
    pub(super) fn ringed(&mut self) -> Option<usize> {
        let ring = self.cursor.ring.as_mut()?;
        if self.nodes.get(ring.at).is_some_and(|n| n.key == ring.key) {
            return Some(ring.at);
        }
        #[cfg(test)]
        {
            self.cursor.searches += 1;
        }
        match self.nodes.iter().position(|n| n.key == ring.key) {
            Some(i) => ring.at = i,
            None => self.cursor.ring = None,
        }
        self.cursor.ring.as_ref().map(|r| r.at)
    }

    fn set_ring(&mut self, at: usize, rect: Rect) {
        let Some(n) = self.nodes.get(at) else { return };
        self.cursor.ring = Some(Ring { key: n.key.clone(), at });
        let on_screen = rect.center() + self.offset + self.pos[at] * self.zoom;
        if !rect.shrink(EDGE).contains(on_screen) {
            self.offset = -self.pos[at] * self.zoom;
            self.still();
        }
    }

    /// The person moved the view: nothing else does until they ask.
    fn still(&mut self) {
        self.auto_fit = false;
        self.glide = None;
    }

    /// The keys of the picture while it has the keyboard; `current` is the open note.
    pub(super) fn keyboard(&mut self, ui: &Ui, resp: &Response, rect: Rect, current: Option<&str>) -> Option<GraphClick> {
        self.cursor.picture = Some(resp.id);
        if std::mem::take(&mut self.cursor.take) {
            resp.request_focus();
        }
        if resp.has_focus() {
            crate::clickable::canvas_focus::mark(ui.ctx(), resp.id);
        }
        if !resp.has_focus() || egui::Popup::is_any_open(ui.ctx()) {
            return None;
        }
        self.view_keys(ui);
        let click = self.ring_press(ui).and_then(|p| self.ring_key(p, rect, current));
        // the arrows are the graph's; Tab and Escape only while there is a ring, so Tab leaves the picture without one
        let ring = self.cursor.ring.is_some();
        ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, tab: ring, escape: ring }));
        click
    }

    /// Shift+arrows pan, + and - zoom about the middle, 0 and F fit.
    fn view_keys(&mut self, ui: &Ui) {
        let (mut by, mut factor, mut fit) = (Vec2::ZERO, 1.0, false);
        ui.input_mut(|i| {
            for (key, dir) in ARROWS {
                if i.consume_key(Modifiers::SHIFT, key) {
                    by -= dir * PAN_STEP;
                }
            }
            if i.consume_key(Modifiers::NONE, Key::Plus) | i.consume_key(Modifiers::NONE, Key::Equals) {
                factor = ZOOM_STEP;
            }
            if i.consume_key(Modifiers::NONE, Key::Minus) {
                factor = 1.0 / ZOOM_STEP;
            }
            // `|`, not `||`: both presses are taken
            fit = i.consume_key(Modifiers::NONE, Key::Num0) | i.consume_key(Modifiers::NONE, Key::F);
        });
        if by != Vec2::ZERO {
            self.offset += by;
            self.still();
        }
        if factor != 1.0 {
            let zoom = (self.zoom * factor).clamp(self.zoom_range().0, self.zoom_range().1);
            self.offset *= zoom / self.zoom;
            self.zoom = zoom;
            self.still();
        }
        if fit {
            self.auto_fit = true;
            self.fit_to = None;
            self.glide = None;
        }
    }

    fn ring_press(&self, ui: &Ui) -> Option<Press> {
        let ring = self.cursor.ring.is_some();
        ui.input_mut(|i| {
            if let Some((_, dir)) = ARROWS.into_iter().find(|(key, _)| i.consume_key(Modifiers::NONE, *key)) {
                return Some(Press::Arrow(dir));
            }
            if !ring {
                return None;
            }
            // Shift+Tab first: a plain Tab takes it too
            if i.consume_key(Modifiers::SHIFT, Key::Tab) {
                return Some(Press::Tab(-1));
            }
            if i.consume_key(Modifiers::NONE, Key::Tab) {
                return Some(Press::Tab(1));
            }
            if i.consume_key(Modifiers::NONE, Key::Enter) {
                return Some(Press::Open);
            }
            i.consume_key(Modifiers::NONE, Key::Escape).then_some(Press::Drop)
        })
    }

    fn ring_key(&mut self, press: Press, rect: Rect, current: Option<&str>) -> Option<GraphClick> {
        match (press, self.ringed()) {
            (Press::Arrow(_), None) => {
                if let Some(i) = self.first_ring(current) {
                    self.cursor.walk.clear();
                    self.set_ring(i, rect);
                }
            }
            (Press::Arrow(dir), Some(at)) => {
                let place = |i: usize| (self.pos[i].x, self.pos[i].y);
                if let Some(i) = nearest_towards(self.pos.len(), place, at, (dir.x, dir.y)) {
                    self.cursor.walk.clear();
                    self.set_ring(i, rect);
                }
            }
            (Press::Tab(by), Some(at)) => self.walk_ring(at, by, rect),
            (Press::Open, Some(at)) => return self.open_node(at),
            (Press::Drop, _) => self.cursor.ring = None,
            _ => {}
        }
        None
    }

    /// The open note, else the node nearest to the middle of the view.
    fn first_ring(&self, current: Option<&str>) -> Option<usize> {
        let middle = -self.offset / self.zoom;
        let open = current.and_then(|k| self.nodes.iter().position(|n| n.key == k));
        open.or_else(|| (0..self.pos.len()).min_by(|a, b| (self.pos[*a] - middle).length_sq().total_cmp(&(self.pos[*b] - middle).length_sq())))
    }

    fn walk_ring(&mut self, at: usize, by: isize, rect: Rect) {
        let fresh = self.cursor.walk.is_empty();
        if fresh {
            self.cursor.walk = walk_order(self.nodes.len(), &self.edges, &self.hit_flags, at).into_iter().map(|i| self.nodes[i].key.clone()).collect();
        }
        let hits = self.hit_flags.iter().filter(|h| **h).count();
        // a new walk through hits, begun at a node that is none, begins at one of their ends
        let outside = fresh && hits > 0 && self.hit_flags.get(at) != Some(&true);
        let found = self.cursor.walk.iter().position(|k| *k == self.nodes[at].key).filter(|_| !outside);
        let len = self.cursor.walk.len() as isize;
        let to = match found {
            Some(p) => (p as isize + by).rem_euclid(len),
            None if by > 0 => 0,
            None => hits.max(1) as isize - 1,
        };
        let next = self.cursor.walk.get(to as usize).and_then(|k| self.nodes.iter().position(|n| n.key == *k));
        match next {
            Some(i) => self.set_ring(i, rect),
            None => self.cursor.walk.clear(),
        }
    }

    /// What Enter does on the ringed node, and a click on a node: open the note (a hit at its first match), or create it.
    pub(super) fn open_node(&self, i: usize) -> Option<GraphClick> {
        let n = self.nodes.get(i).filter(|n| !tags::is_tag(n))?;
        Some(match &n.rel {
            // a hit opens at its first match (LINK-082)
            Some(r) => match self.first_match(i) {
                Some((line, col)) => GraphClick::OpenAt { rel: r.clone(), line, col },
                None => GraphClick::Open(r.clone()),
            },
            None => GraphClick::Create(n.label.clone()),
        })
    }

    /// The ring with the name of its node, and the line below that names the keys, while the picture has the keyboard.
    pub(super) fn draw_keyboard(&mut self, painter: &Painter, cam: Cam, rect: Rect, keys: &Keymap) {
        let p = theme::palette();
        if let Some(i) = self.ringed() {
            let at = cam.to_screen(self.pos[i]);
            let r = self.dot(i) * cam.zoom.clamp(0.5, 2.0) + 5.0;
            painter.circle_stroke(at, r, Stroke::new(2.0, p.text_strong));
            let name = painter.layout_no_wrap(self.nodes[i].label.clone(), theme::body_font(), p.text_strong);
            let place = Align2::CENTER_TOP.anchor_size(at + Vec2::new(0.0, r + 2.0), name.size());
            painter.rect_filled(place.expand(2.0), 3.0, p.bg_primary);
            painter.galley(place.min, name, p.text_strong);
        }
        let menu = keys.hint(Action::MAIL_MENU).unwrap_or_else(|| "—".to_string());
        let line = painter.layout(crate::i18n::tr_args("graph-keys", &[("menu", &menu)]), theme::mark_font(), p.muted, (rect.width() - 12.0).max(40.0));
        let place = Align2::CENTER_BOTTOM.anchor_size(rect.center_bottom() - Vec2::new(0.0, if rect.width() < 500.0 { 18.0 } else { 4.0 }), line.size());
        painter.rect_filled(place.expand(2.0), 3.0, p.bg_primary);
        painter.galley(place.min, line, p.muted);
    }
}
