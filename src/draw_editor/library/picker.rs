//! The picker (SHAPE-020): the search of the panel as a small window at the pointer. Enter puts the chosen shape there, Esc closes it
//! and the canvas has the keyboard again, and so does a click outside, which does not reach the board. Without shapes to offer it says
//! why. With nothing typed the shapes used last come first, so the key and Enter repeat the last one.

use super::card::{chosen_article, line, summary, text_height};
use super::person::{shape_key, Person};
use super::rows::{picker_hits, Hit};
use crate::diagram_canvas::{panel_frame, UiRects};
use crate::draw_editor::pick_list;
use crate::shapes::{typed_article, Catalogue};
use crate::virtual_list::RowHeights;
use eframe::egui::{self, Pos2, Ui, Vec2};
use std::collections::HashMap;

const WIDTH: f32 = 340.0;
const LIST: f32 = 320.0;

pub enum Outcome {
    Open,
    Close,
    Insert(Hit, Option<String>),
}

pub struct Picker {
    /// the view it belongs to
    pub owner: egui::Id,
    /// where it was opened on screen, and the point of the board the shape goes to
    pub screen: Pos2,
    pub world: Pos2,
    text: String,
    sel: usize,
    hits: Vec<Hit>,
    /// the revision of the catalogue and the text the hits were made for
    made: Option<(u64, String)>,
    heights: RowHeights,
    fresh: bool,
}

impl Picker {
    pub fn new(owner: egui::Id, screen: Pos2, world: Pos2) -> Picker {
        Picker { owner, screen, world, text: String::new(), sel: 0, hits: vec![], made: None, heights: RowHeights::default(), fresh: true }
    }

    /// Makes the hits again when the text or the catalogue changed.
    fn refresh(&mut self, catalogue: &Catalogue, revision: u64, person: &Person) {
        if !self.made.as_ref().is_some_and(|(r, t)| *r == revision && *t == self.text) {
            self.hits = picker_hits(catalogue, person, &self.text);
            self.made = Some((revision, self.text.clone()));
            self.sel = 0;
        }
    }

    /// `here`: the keys are the canvas's, else the list reads none (DRAW-036).
    pub fn show(&mut self, ctx: &egui::Context, here: bool, from: Result<(&Catalogue, u64), String>, person: &Person, articles: &HashMap<String, String>, rects: &mut UiRects) -> Outcome {
        let id = self.owner.with("shape-picker");
        crate::overlay::register(ctx, id);
        if (here && crate::overlay::take_esc(ctx, id)) || pick_list::clicked_outside(ctx, id) {
            return Outcome::Close;
        }
        let area = egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(self.screen).constrain(true);
        let (catalogue, revision) = match from {
            Ok(shapes) => shapes,
            Err(why) => {
                area.show(ctx, |ui| {
                    panel_frame(ui.visuals()).show(ui, |ui| {
                        ui.set_width(WIDTH);
                        let said = ui.label(why);
                        rects.push("picker-why", said.rect);
                    });
                });
                return Outcome::Open;
            }
        };
        self.refresh(catalogue, revision, person);
        let (moved, enter) = if here { pick_list::keys(ctx, &mut self.sel, self.hits.len()) } else { (false, false) };
        let mut picked = enter.then_some(self.sel);
        area.show(ctx, |ui| {
            panel_frame(ui.visuals()).show(ui, |ui| {
                ui.set_width(WIDTH);
                let field = ui.add(egui::TextEdit::singleline(&mut self.text).hint_text(crate::i18n::tr("shapes-search-hint")).desired_width(WIDTH));
                rects.push("picker-search", field.rect);
                if std::mem::take(&mut self.fresh) {
                    field.request_focus();
                }
                if let Some(i) = self.list(ui, catalogue, articles, rects, moved) {
                    picked = Some(i);
                }
            });
        });
        match picked.and_then(|i| self.hits.get(i)) {
            // an article number typed in full is the one that is put in
            Some(hit) => Outcome::Insert(*hit, hit.shape(catalogue).and_then(|(_, s)| typed_article(s, &self.text)).map(str::to_string)),
            None => Outcome::Open,
        }
    }

    /// The hits, the chosen one marked; returns the one clicked.
    fn list(&mut self, ui: &mut Ui, catalogue: &Catalogue, articles: &HashMap<String, String>, rects: &mut UiRects, moved: bool) -> Option<usize> {
        if self.hits.is_empty() {
            ui.label(crate::i18n::tr("shapes-nothing-found"));
            return None;
        }
        let (mut clicked, mut focused) = (None, None);
        // two rows of text: the name, and the ports
        let text_row = text_height(ui);
        let row = 2.0 * text_row + 8.0;
        let scroll = pick_list::scroll(ui, LIST, row, moved.then_some(self.sel));
        let (hits, sel, text) = (&self.hits, self.sel, self.text.as_str());
        scroll.show(ui, |ui| {
            self.heights.show(ui, hits.len(), row, |ui, i| {
                let Some((set, shape)) = hits[i].shape(catalogue) else { return };
                let (rect, resp) = pick_list::row(ui, row, i == sel);
                let key = shape_key(&set.origin, shape);
                let article = typed_article(shape, text).or_else(|| chosen_article(articles, &key, shape)).map_or(String::new(), |a| format!(" · {a}"));
                line(ui, rect.min + Vec2::new(6.0, 3.0), rect.width() - 12.0, &format!("{}{article}", shape.name), ui.visuals().strong_text_color());
                line(ui, rect.min + Vec2::new(6.0, 5.0 + text_row), rect.width() - 12.0, &summary(shape), ui.visuals().text_color());
                rects.push(format!("picker-hit:{key}"), rect);
                pick_list::took(ui, &resp, i, &mut focused, &mut clicked);
            });
        });
        self.sel = focused.unwrap_or(self.sel);
        clicked
    }
}
