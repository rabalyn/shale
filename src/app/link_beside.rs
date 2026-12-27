//! The card beside the open list of a link source in the window (#1625, EXT-466 to EXT-468): the highlighted row's card, asked for and
//! drawn as the card of a link is. The list only reports ([`crate::link_beside::report`]).

use super::ShaleApp;
use crate::link_beside::{self, Report, Step};
use crate::link_card::Key;
use crate::link_preview::{size_of, Content, Target};
use eframe::egui::{self, Rect, Ui};
use std::time::Duration;

impl ShaleApp {
    /// After the layout: the card of the highlighted row beside the list that was drawn; nothing without one.
    pub(super) fn link_beside_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let Some(Report { url, list, line }) = link_beside::take(&ctx) else {
            self.link_preview.beside.close();
            return;
        };
        // (where the card would not fit, nothing is asked either)
        let room = link_beside::place(ctx.content_rect(), list, line, size_of(&self.cfg).x);
        let key = url.filter(|_| room.is_some()).and_then(|url| match self.card_target(Target::Web { url }) {
            Target::Card { key } => Some(key),
            _ => None,
        });
        let now = ctx.input(|i| i.time);
        match self.link_preview.beside.follow(&self.link_preview.cards, key.as_ref(), now) {
            Step::Nothing => {}
            Step::Wait(seconds) => ctx.request_repaint_after(Duration::from_secs_f64(seconds)),
            Step::Ask => {
                if let Some(key) = &key {
                    self.ask_card(&ctx, &Content::Card(key.clone()));
                    let view = self.link_preview.cards.view(key, crate::time::now());
                    if view.asking || view.why.is_some() {
                        self.link_preview.beside.sent(key);
                    }
                }
            }
        }
        if let Some((key, room)) = key.zip(room) {
            self.draw_link_beside(ui, &key, (room, line));
        }
    }

    /// The card of `key` in `room`, moved up when it is higher than that (EXT-531), once there is something to show; it takes no pointer
    /// and no keyboard.
    fn draw_link_beside(&mut self, ui: &mut Ui, key: &Key, (room, line): (Rect, Rect)) {
        let now = crate::time::now();
        let view = self.link_preview.cards.view(key, now);
        if view.card.is_none() && view.why.is_none() && !view.asking {
            return;
        }
        let fonts = self.fonts.editor();
        let pictures = self.addons_app.link_pictures();
        let cards = &self.link_preview.cards;
        let frame = egui::Frame::popup(ui.style());
        let room = self.link_preview.beside.height(key).map_or(room, |height| link_beside::fit(ui.ctx().content_rect(), line, room, height));
        let inside = room.size() - frame.total_margin().sum();
        let shown = egui::Area::new(egui::Id::unique("link-beside")).order(egui::Order::Foreground).fixed_pos(room.min).constrain(false).interactable(false).show(ui.ctx(), |ui| {
            frame
                .show(ui, |ui| {
                    ui.set_width(inside.x);
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    // (cut to the height of the room; it does not scroll, for it takes no pointer)
                    let cut = egui::ScrollArea::vertical().max_height(inside.y).min_scrolled_height(inside.y).scroll_source(egui::scroll_area::ScrollSource::NONE);
                    let drawn = cut.scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                        ui.set_width(inside.x);
                        crate::fonts::with_area(ui, &fonts.rendered, |ui| cards.show(ui, key, now, fonts.rendered.size, &pictures));
                    });
                    drawn.content_size.y
                })
                .inner
        });
        let high = shown.inner + frame.total_margin().sum().y;
        if self.link_preview.beside.measured(key, high) {
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
#[path = "link_beside_ui_tests.rs"]
mod tests;
