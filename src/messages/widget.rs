//! A message as a toast and the bell draw it (NOTIF-178): its text, and the links of what it names.

use super::Link;
use crate::theme;
use eframe::egui::{self, Label, RichText, Sense, Shape, Ui};

/// The text and the links of a message; answers the link that was clicked. With `selectable` (the bell's list) the text
/// can be selected and copied, also when it is a link itself.
pub(crate) fn body(ui: &mut Ui, text: &str, links: &[Link], selectable: bool) -> Option<usize> {
    let mut clicked = None;
    if let [Link { label: None, .. }] = links {
        let rich = RichText::new(text).color(theme::palette().accent);
        let resp = if selectable {
            let bg = ui.painter().add(Shape::Noop);
            let resp = ui.add(Label::new(rich).wrap().selectable(true));
            crate::clickable::marked(ui, bg, resp.interact(Sense::click()))
        } else {
            crate::clickable::clickable(ui, Label::new(rich).wrap())
        };
        if resp.clicked() {
            clicked = Some(0);
        }
        return clicked;
    }
    ui.add(Label::new(RichText::new(text).color(theme::palette().text)).wrap().selectable(selectable));
    if !links.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for (i, link) in links.iter().enumerate() {
                let Some(label) = &link.label else { continue };
                let rich = RichText::new(label).color(theme::palette().accent).underline();
                if crate::clickable::clickable(ui, egui::Label::new(rich)).clicked() {
                    clicked = Some(i);
                }
            }
        });
    }
    clicked
}
