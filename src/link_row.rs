//! The links of the add-ons at the host's places, drawn (EXT-241, EXT-242, #1240): a text button without a frame per link, dimmed when its add-on is
//! off or not installed, with the add-on's name as the tooltip, and the line "and N more" when a place has more than it draws (EXT-240). This file only
//! draws and says what was clicked; what to draw comes from the shell (`extension::app::links`) and a click is handed back, so no feature has to reach
//! another one. A click never runs add-on code: the window only opens the add-on's page (EXT-235).

use crate::i18n::{tr, tr_args};
use eframe::egui::{self, RichText, Ui};

/// One link to draw.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    /// The add-on whose page the link opens.
    pub addon: String,
    /// The section of that page, none for the page itself.
    pub section: Option<String>,
    pub label: String,
    /// The tooltip: whose link it is ("X add-on").
    pub tip: String,
    /// The add-on is off or not installed: the link is dimmed but still leads to its page (EXT-242).
    pub dim: bool,
}

/// What a place draws: the links it shows and the number of the rest.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Links {
    pub items: Vec<Item>,
    pub more: usize,
}

impl Links {
    /// Nothing to draw: the place stays as it is without add-ons.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.more == 0
    }

    /// The same links, only those of add-on `addon` (the row of an add-on in Settings → Add-ons).
    pub fn of(&self, addon: &str) -> Links {
        Links { items: self.items.iter().filter(|i| i.addon == addon).cloned().collect(), more: 0 }
    }
}

/// What a click on a link asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Click {
    /// Open the page of the add-on, at the section when there is one.
    Open { addon: String, section: Option<String> },
    /// The line "and N more": open Settings → Add-ons.
    More,
}

/// Draws the links of a place in a line that wraps, then the line "and N more" when `links.more` is not 0. The click, if any.
pub fn show(ui: &mut Ui, links: &Links) -> Option<Click> {
    if links.is_empty() {
        return None;
    }
    let mut click = None;
    ui.horizontal_wrapped(|ui| {
        for item in &links.items {
            let colour = if item.dim { ui.visuals().weak_text_color() } else { ui.visuals().hyperlink_color };
            let r = crate::clickable::pointer(ui.add(egui::Button::new(RichText::new(&item.label).color(colour)).frame(false))).on_hover_text(&item.tip);
            if r.clicked() {
                click = Some(Click::Open { addon: item.addon.clone(), section: item.section.clone() });
            }
        }
        if links.more > 0 {
            let text = tr_args("addon-links-more", &[("count", &links.more.to_string())]);
            let button = egui::Button::new(RichText::new(text).color(ui.visuals().weak_text_color())).frame(false);
            if crate::clickable::pointer(ui.add(button)).on_hover_text(tr("addon-links-more-tip")).clicked() {
                click = Some(Click::More);
            }
        }
    });
    click
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};

    /// One egui context that draws something in a panel each frame.
    struct H {
        ctx: egui::Context,
        t: f64,
        texts: Vec<(String, Pos2)>,
    }

    impl H {
        fn new() -> H {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx);
            H { ctx, t: 0.0, texts: vec![] }
        }

        fn frame<R>(&mut self, events: Vec<Event>, mut draw: impl FnMut(&mut Ui) -> Option<R>) -> Option<R> {
            self.t += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))), time: Some(self.t), events, ..Default::default() };
            let mut res = None;
            let mut out = self.ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| res = draw(ui));
            });
            out.textures_delta.clear();
            self.texts.clear();
            for c in &out.shapes {
                collect(&c.shape, &mut self.texts);
            }
            res
        }

        /// Where the text `text` was drawn last frame (a point inside it).
        fn at(&self, text: &str) -> Pos2 {
            self.texts.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("no {text:?} drawn: {:?}", self.texts)).1 + Vec2::new(4.0, 6.0)
        }

        /// Move to `p`, press and release the primary button there; what the draw function said on the way.
        fn click<R>(&mut self, p: Pos2, mut draw: impl FnMut(&mut Ui) -> Option<R>) -> Option<R> {
            let button = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.frame(vec![Event::PointerMoved(p)], &mut draw);
            let pressed = self.frame(vec![button(true)], &mut draw);
            self.frame(vec![button(false)], &mut draw).or(pressed)
        }
    }

    fn collect(shape: &egui::Shape, out: &mut Vec<(String, Pos2)>) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.pos)),
            egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
            _ => {}
        }
    }

    fn item(addon: &str, section: Option<&str>, label: &str, dim: bool) -> Item {
        Item { addon: addon.into(), section: section.map(str::to_string), label: label.into(), tip: format!("{addon} add-on"), dim }
    }

    fn key(key: Key, pressed: bool) -> Event {
        Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }
    }

    // spec: EXT-241
    #[test]
    fn ext_241_a_click_on_a_link_says_which_page_and_section_and_a_dimmed_link_opens_its_page_too() {
        let links = Links { items: vec![item("a", Some("importer.import"), "First", false), item("b", None, "Second", true)], more: 0 };
        let mut h = H::new();
        h.frame(vec![], |ui| show(ui, &links));
        let p = h.at("Second");
        assert_eq!(h.click(p, |ui| show(ui, &links)), Some(Click::Open { addon: "b".into(), section: None }));
        let p = h.at("First");
        assert_eq!(h.click(p, |ui| show(ui, &links)), Some(Click::Open { addon: "a".into(), section: Some("importer.import".into()) }));
    }

    // spec: EXT-241
    #[test]
    fn ext_241_a_link_is_a_focusable_widget_and_enter_opens_its_page() {
        let links = Links { items: vec![item("a", Some("status"), "Only link", false)], more: 0 };
        let mut h = H::new();
        h.frame(vec![], |ui| show(ui, &links));
        h.frame(vec![key(Key::Tab, true)], |ui| show(ui, &links));
        h.frame(vec![key(Key::Tab, false)], |ui| show(ui, &links));
        let pressed = h.frame(vec![key(Key::Enter, true)], |ui| show(ui, &links));
        let after = h.frame(vec![key(Key::Enter, false)], |ui| show(ui, &links));
        assert_eq!(pressed.or(after), Some(Click::Open { addon: "a".into(), section: Some("status".into()) }), "Tab reached the link and Enter opened it");
    }

    // spec: EXT-240
    #[test]
    fn ext_240_the_line_and_n_more_is_drawn_after_the_links_and_leads_to_settings_add_ons() {
        let links = Links { items: vec![item("a", None, "One", false)], more: 3 };
        let mut h = H::new();
        h.frame(vec![], |ui| show(ui, &links));
        let p = h.at("and 3 more…");
        assert_eq!(h.click(p, |ui| show(ui, &links)), Some(Click::More));
        // nothing to draw: the place stays as it is (EXT-239); a row of an add-on holds only its own links
        assert!(Links::default().is_empty() && !links.is_empty());
        assert_eq!(links.of("a").items.len(), 1);
        assert!(links.of("zzz").items.is_empty());
    }

    // spec: EXT-239
    #[test]
    fn ext_239_the_new_note_menu_draws_the_links_below_the_templates_and_a_click_is_a_pick() {
        use crate::templates::{new_note_menu, List, Pick};
        let links = Links { items: vec![item("a", Some("status"), "Note of a kind", false)], more: 0 };
        let list = List::default();
        let mut h = H::new();
        h.frame(vec![], |ui| new_note_menu(ui, &list, &[], &links));
        let p = h.at("Note of a kind");
        assert_eq!(h.click(p, |ui| new_note_menu(ui, &list, &[], &links)), Some(Pick::AddonLink(Click::Open { addon: "a".into(), section: Some("status".into()) })));
        // the menu without links is the menu it was
        h.frame(vec![], |ui| new_note_menu(ui, &list, &[], &Links::default()));
        assert!(!h.texts.iter().any(|(t, _)| t == "Note of a kind"));
    }

    // spec: EXT-241
    #[test]
    fn ext_241_no_add_on_id_is_in_the_link_code() {
        // the code that reads, orders, draws and opens the links is data driven: the add-ons that ship are not named in it (as the scan of EXT-130)
        let names: Vec<String> = [["zam", "mad"], ["doku", "wiki"], ["x", "wiki"], ["pa", "per"]].iter().map(|p| p.concat()).collect();
        for (file, text) in [("link_row.rs", include_str!("link_row.rs")), ("app/addon_links.rs", include_str!("app/addon_links.rs")), ("extension/app/links.rs", include_str!("extension/app/links.rs"))] {
            let code = text.split("#[cfg(test)]").next().unwrap_or_default().to_lowercase();
            for name in &names {
                assert!(!code.contains(name.as_str()), "{file} names the add-on {name}");
            }
        }
    }
}
