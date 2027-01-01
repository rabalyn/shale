//! One line of the shape panel: a heading that folds, a shape with its small picture, name, description, ports and article number
//! (SHAPE-018), or a plain line. No shape is a bare icon. The text of a set is shown as plain text, cut to the line, so that no set
//! makes a line higher or wider. A click only says what it asks for; the panel does it after the list is drawn.

use super::names::shown_kind;
use super::person::{shape_key, Person};
use super::rows::{Hit, Row};
use crate::clickable::ComboBoxPointer;
use crate::diagram_canvas::UiRects;
use crate::shapes::{look, Body, Catalogue, Dir, Shape, Stroke as Drawn};
use eframe::egui::{self, text::LayoutJob, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2};
use std::collections::HashMap;

/// The least height of a heading: its checkbox needs it.
const HEAD_LEAST: f32 = 24.0;
const PICTURE: f32 = 52.0;
const INDENT: f32 = 10.0;
/// The most of a list of ports that the tooltip shows.
const TOOLTIP: usize = 600;

/// The height of one row of text of the list, in the normal size (CFG-100).
pub fn text_height(ui: &Ui) -> f32 {
    ui.fonts_mut(|f| f.row_height(&crate::theme::body_font()))
}

/// The height of a heading.
pub fn head_height(ui: &Ui) -> f32 {
    (text_height(ui) + 8.0).max(HEAD_LEAST)
}

/// What a click or a drag in the list asks for.
pub enum Act {
    Fold(String),
    Switch(String),
    Place(Hit),
    Drag(Hit),
    Star(String),
    Article(String, String),
    Link(String),
}

/// What the lines are drawn from.
pub struct Lines<'a> {
    pub catalogue: &'a Catalogue,
    pub person: &'a Person,
    /// the article number chosen for a shape; none chosen is the first one
    pub articles: &'a HashMap<String, String>,
    pub rects: &'a mut UiRects,
    pub acts: Vec<Act>,
}

impl Lines<'_> {
    pub fn show(&mut self, ui: &mut Ui, row: &Row) {
        match row {
            Row::Head { key, title, count, depth, open, switch } => {
                // the line of the broken files says their number itself
                let title = if key == "problems" { title.clone() } else { format!("{title} ({count})") };
                self.head(ui, key, &title, *depth, *open, *switch);
            }
            Row::Shape { at, depth } => self.shape(ui, *at, *depth),
            Row::About { key, open } => self.about_line(ui, key, *open),
            Row::Notice { set } => self.notice(ui, *set),
            Row::Text { text, depth } => {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(f32::from(*depth) * INDENT);
                    ui.add(egui::Label::new(text).wrap());
                });
            }
        }
    }

    fn head(&mut self, ui: &mut Ui, key: &str, title: &str, depth: u8, open: bool, switch: Option<bool>) {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), head_height(ui)), Sense::click());
        let resp = crate::clickable::pointer(resp);
        self.rects.push(format!("head:{key}"), rect);
        if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(4), ui.visuals().widgets.hovered.weak_bg_fill);
        }
        let x = rect.min.x + f32::from(depth) * INDENT;
        let color = ui.visuals().strong_text_color();
        ui.painter().text(Pos2::new(x + 6.0, rect.center().y), egui::Align2::CENTER_CENTER, if open { "⏷" } else { "⏵" }, crate::theme::mark_font(), color);
        let room = rect.max.x - x - 16.0 - if switch.is_some() { 28.0 } else { 0.0 };
        line(ui, Pos2::new(x + 16.0, rect.center().y - text_height(ui) / 2.0), room, title, color);
        let mut switched = false;
        if let Some(mut on) = switch {
            let at = Rect::from_min_size(Pos2::new(rect.max.x - 24.0, rect.center().y - 10.0), Vec2::new(22.0, 20.0));
            let mut child = ui.new_child(UiBuilder::new().max_rect(at).id_salt(("switch", key)));
            let toggle = crate::clickable::pointer(child.checkbox(&mut on, "")).on_hover_text(crate::i18n::tr("shapes-library-on"));
            self.rects.push(format!("switch:{key}"), toggle.rect);
            if toggle.changed() {
                self.acts.push(Act::Switch(key.to_string()));
                switched = true;
            }
        }
        crate::clickable::focus_ring(ui, &resp);
        if resp.clicked() && !switched {
            self.acts.push(Act::Fold(key.to_string()));
        }
    }

    /// "About these shapes": a quiet line that folds (SHAPE-104).
    fn about_line(&mut self, ui: &mut Ui, key: &str, open: bool) {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), head_height(ui)), Sense::click());
        let resp = crate::clickable::pointer(resp);
        self.rects.push(format!("about:{key}"), rect);
        let color = if resp.hovered() { ui.visuals().strong_text_color() } else { ui.visuals().weak_text_color() };
        let x = rect.min.x + INDENT;
        ui.painter().text(Pos2::new(x + 6.0, rect.center().y), egui::Align2::CENTER_CENTER, if open { "⏷" } else { "⏵" }, crate::theme::mark_font(), color);
        line(ui, Pos2::new(x + 16.0, rect.center().y - text_height(ui) / 2.0), rect.max.x - x - 16.0, &crate::i18n::tr("shapes-about"), color);
        crate::clickable::focus_ring(ui, &resp);
        if resp.clicked() {
            self.acts.push(Act::Fold(key.to_string()));
        }
    }

    /// The notice, the source of the set and the maker's address, which opens only on a click (SHAPE-024, SHAPE-104).
    fn notice(&mut self, ui: &mut Ui, set: usize) {
        let Some(set) = self.catalogue.sets.get(set) else { return };
        let Some(notice) = set.notice_in(&crate::i18n::language_tag()) else { return };
        ui.horizontal(|ui| {
            ui.add_space(INDENT + 16.0);
            ui.vertical(|ui| {
                let weak = |text: &str| egui::Label::new(egui::RichText::new(text).weak()).wrap();
                ui.add(weak(notice));
                ui.add(weak(&crate::i18n::tr_args("shapes-source", &[("source", &set.source)])));
                let Some(url) = &set.maker_url else { return };
                let link = crate::clickable::pointer(ui.link(url));
                self.rects.push("about-link".to_string(), link.rect);
                if link.clicked() {
                    self.acts.push(Act::Link(url.clone()));
                }
            });
        });
    }

    fn shape(&mut self, ui: &mut Ui, at: Hit, depth: u8) {
        let Some((set, shape)) = at.shape(self.catalogue) else { return };
        let key = shape_key(&set.origin, shape);
        // name, description, ports, then the article number, which is a box when there is a choice
        let text_row = text_height(ui);
        let (step, article_height) = (text_row + 2.0, (text_row + 6.0).max(22.0));
        let height = 6.0 + 3.0 * step + article_height;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click_and_drag());
        let resp = crate::clickable::pointer(resp);
        self.rects.push(format!("shape:{key}"), rect);
        if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(6), ui.visuals().widgets.hovered.weak_bg_fill);
        }
        let left = rect.min.x + f32::from(depth) * INDENT;
        let (strong, weak) = (ui.visuals().strong_text_color(), ui.visuals().weak_text_color());
        picture(ui, Rect::from_min_size(Pos2::new(left + 2.0, rect.min.y + 6.0), Vec2::splat(PICTURE)), shape);
        let text = left + PICTURE + 10.0;
        let ports = summary(shape);
        line(ui, Pos2::new(text, rect.min.y + 4.0), rect.max.x - text - 46.0, &shape.name, strong);
        line(ui, Pos2::new(text, rect.min.y + 4.0 + step), rect.max.x - text, about(shape), weak);
        line(ui, Pos2::new(text, rect.min.y + 4.0 + 2.0 * step), rect.max.x - text, &ports, ui.visuals().text_color());
        self.article(ui, &key, shape, Rect::from_min_max(Pos2::new(text, rect.min.y + 4.0 + 3.0 * step), Pos2::new(rect.max.x - 4.0, rect.max.y - 2.0)));
        crate::clickable::focus_ring(ui, &resp);
        self.marks(ui, &key, shape, rect);
        if resp.clicked() {
            self.acts.push(Act::Place(at));
        }
        if resp.drag_started() {
            self.acts.push(Act::Drag(at));
        }
        resp.on_hover_text(hover_text(shape, &ports));
    }

    /// The article number; with two or more variants the person picks one.
    fn article(&mut self, ui: &mut Ui, key: &str, shape: &Shape, at: Rect) {
        let weak = ui.visuals().weak_text_color();
        let Some(first) = shape.variants.first() else { return };
        if shape.variants.len() == 1 {
            line(ui, at.min + Vec2::new(0.0, 2.0), at.width(), &first.article, weak);
            return;
        }
        let chosen = chosen_article(self.articles, key, shape).unwrap_or(&first.article);
        let shown = |article: &str, label: Option<&str>| label.map_or_else(|| article.to_string(), |l| format!("{article} ({l})"));
        let selected = shape.variants.iter().find(|v| v.article == chosen).map_or_else(|| chosen.to_string(), |v| shown(&v.article, v.label.as_deref()));
        let mut child = ui.new_child(UiBuilder::new().max_rect(at).id_salt(("article", key)));
        let combo = egui::ComboBox::from_id_salt(("article", key)).selected_text(selected).width(at.width() - 12.0).truncate();
        let rect = combo.show_pointer(&mut child, |ui| {
            for v in &shape.variants {
                let choice = ui.selectable_label(v.article == chosen, shown(&v.article, v.label.as_deref()));
                self.rects.push(format!("article-choice:{}", v.article), choice.rect);
                if choice.clicked() {
                    self.acts.push(Act::Article(key.to_string(), v.article.clone()));
                }
            }
        });
        self.rects.push(format!("article:{key}"), rect.response.rect);
    }

    /// The star of a favourite, and the button that opens the device page (only on a click).
    fn marks(&mut self, ui: &mut Ui, key: &str, shape: &Shape, card: Rect) {
        let star = Rect::from_min_size(Pos2::new(card.max.x - 22.0, card.min.y + 2.0), Vec2::splat(20.0));
        let on = self.person.favourites.iter().any(|f| f == key);
        let tip = if on { crate::i18n::tr("shapes-favourite-remove") } else { crate::i18n::tr("shapes-favourite-add") };
        if small(ui, star, ("star", key), if on { "★" } else { "☆" }, on).on_hover_text(tip).clicked() {
            self.acts.push(Act::Star(key.to_string()));
        }
        self.rects.push(format!("star:{key}"), star);
        let Some(url) = shape.url.as_deref().filter(|u| u.starts_with("https://") || u.starts_with("http://")) else { return };
        let link = star.translate(Vec2::new(-22.0, 0.0));
        let tip = format!("{}\n{url}", crate::i18n::tr("shapes-device-page"));
        if small(ui, link, ("link", key), "↗", false).on_hover_text(tip).clicked() {
            self.acts.push(Act::Link(url.to_string()));
        }
        self.rects.push(format!("link:{key}"), link);
    }
}

/// What a line says when the pointer rests on it: name, description, ports and where this is from (SHAPE-104).
fn hover_text(shape: &Shape, ports: &str) -> String {
    let mut text = format!("{}\n{}\n{}", shape.name, about(shape), ports.chars().take(TOOLTIP).collect::<String>());
    if !shape.source.is_empty() {
        text.push('\n');
        text.push_str(&crate::i18n::tr_args("shapes-source", &[("source", &shape.source)]));
    }
    text
}

/// The article number that is put in: the one the person chose, else the first one.
pub fn chosen_article<'a>(articles: &HashMap<String, String>, key: &str, shape: &'a Shape) -> Option<&'a str> {
    let chosen = articles.get(key).and_then(|a| shape.variants.iter().find(|v| v.article == *a));
    chosen.or_else(|| shape.variants.first()).map(|v| v.article.as_str())
}

/// The one line that says what the device is: its description, else its title.
fn about(shape: &Shape) -> &str {
    if shape.description.is_empty() {
        &shape.title
    } else {
        &shape.description
    }
}

fn small(ui: &mut Ui, at: Rect, salt: (&str, &str), glyph: &str, on: bool) -> egui::Response {
    let resp = crate::clickable::pointer(ui.interact(at, ui.scope_id().with(salt), Sense::click()));
    let color = if on {
        // as the tool that is on (DRAW-052)
        ui.visuals().selection.stroke.color
    } else if resp.hovered() {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    ui.painter().text(at.center(), egui::Align2::CENTER_CENTER, glyph, crate::theme::body_font(), color);
    crate::clickable::focus_ring(ui, &resp);
    resp
}

/// One line of plain text, cut with "…" at `width`.
pub fn line(ui: &Ui, at: Pos2, width: f32, text: &str, color: Color32) {
    let mut job = LayoutJob::simple_singleline(text.to_string(), crate::theme::body_font(), color);
    job.wrap.max_width = width.max(0.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(at, galley, color);
}

/// The name a list of ports says for a port: its kinds, or its label when Shale knows none.
fn port_name(port_label: &str, kinds: &[&str]) -> String {
    let names: Vec<&str> = kinds.iter().map(|k| shown_kind(k)).filter(|n| !n.is_empty()).collect();
    if names.is_empty() {
        port_label.to_string()
    } else {
        names.join("/")
    }
}

/// The ports as short text with type and direction, equal ones counted: "2x HDMI in, DTP out, LAN".
pub fn summary(shape: &Shape) -> String {
    let mut entries: Vec<(String, Dir, usize)> = Vec::new();
    let mut place: HashMap<(String, u8), usize> = HashMap::new();
    for port in &shape.ports {
        let kinds: Vec<&str> = std::iter::once(&port.kind).chain(&port.modes).map(String::as_str).collect();
        let name = port_name(&port.label, &kinds);
        let at = *place.entry((name.clone(), port.dir as u8)).or_insert_with(|| {
            entries.push((name, port.dir, 0));
            entries.len() - 1
        });
        entries[at].2 += 1;
    }
    let text = |(name, dir, count): &(String, Dir, usize)| {
        let many = if *count > 1 { format!("{count}x ") } else { String::new() };
        let way = match dir {
            Dir::In => format!(" {}", crate::i18n::tr("shapes-dir-in")),
            Dir::Out => format!(" {}", crate::i18n::tr("shapes-dir-out")),
            Dir::Both => String::new(),
        };
        format!("{many}{name}{way}")
    };
    entries.iter().map(text).collect::<Vec<_>>().join(", ")
}

/// The shape as small as the list shows it: its body with the dots of its ports, as on the board, and its picture as large as the body
/// takes it, since the room it has on the board would be too small to see here (SHAPE-110).
fn picture(ui: &Ui, at: Rect, shape: &Shape) {
    // the widths are only estimated: at this size no text is drawn
    let look = look(shape, None, &|text, size| text.chars().count() as f32 * size * 0.55);
    let scale = (at.width() / look.width).min(at.height() / look.height);
    let body = Rect::from_center_size(at.center(), Vec2::new(look.width, look.height) * scale);
    let stroke = Stroke::new(1.2, ui.visuals().text_color());
    let round = if look.body == Body::Wallplate { 5 } else { 1 };
    ui.painter().rect_stroke(body, CornerRadius::same(round), stroke, StrokeKind::Middle);
    strokes(ui, body.shrink(4.0), shape, Stroke::new(1.0, stroke.color));
    for port in &look.ports {
        ui.painter().circle_filled(body.min + Vec2::new(port.x, port.y) * scale, 2.0, stroke.color);
    }
}

/// The picture of `shape`, its box of 100 by 70 as large as fits into `into` and in its middle.
fn strokes(ui: &Ui, into: Rect, shape: &Shape, line: Stroke) {
    let k = (into.width() / 100.0).min(into.height() / 70.0).max(0.0);
    let origin = into.center() - Vec2::new(50.0, 35.0) * k;
    let place = |x: f32, y: f32| origin + Vec2::new(x, y) * k;
    for s in shape.picture.strokes {
        let drawn = match *s {
            Drawn::Rect(x, y, w, h) => egui::Shape::rect_stroke(Rect::from_min_max(place(x, y), place(x + w, y + h)), CornerRadius::ZERO, line, StrokeKind::Middle),
            Drawn::Ellipse(x, y, w, h) => egui::Shape::ellipse_stroke(place(x + w / 2.0, y + h / 2.0), Vec2::new(w, h) / 2.0 * k, line),
            Drawn::Line(points) => egui::Shape::line(points.iter().map(|&[x, y]| place(x, y)).collect(), line),
            Drawn::Polygon(points) => egui::Shape::closed_line(points.iter().map(|&[x, y]| place(x, y)).collect(), line),
        };
        ui.painter().add(drawn);
    }
}
