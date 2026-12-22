//! `![[file.rs]]` and `![[file.rs#L10-L40]]` alone on a line in the reading view (EDIT-205, LINK-025, LINK-026): the
//! lines of the text file as a code block with line numbers, in a frame like the one of an embedded note (LINK-019),
//! with the file's name above it as a link that opens its tab at the first line.

use super::*;
use crate::text_view::embed::{prepare, Embed};

/// Draw the embed `l`, if it is one of a text file. False when it is not: the caller draws it as before.
pub(super) fn show(ui: &mut Ui, vault: &Vault, host: &Path, l: &LinkSpan, look: (f32, bool), out: &mut Option<ReaderAction>) -> bool {
    let Some(embed) = prepare(vault, host, &l.target, l.heading.as_deref()) else { return false };
    let frame = egui::Frame::new().stroke(Stroke::new(1.0, theme::palette().border)).fill(theme::palette().bg_secondary).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin { left: 10, right: 8, top: 4, bottom: 4 });
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        let (name, part, id) = match &embed {
            Embed::Code(c) => (c.name.clone(), c.part.clone(), ui.auto_id_with(("text-embed", &c.rel, &c.part))),
            Embed::Notice(_) => (l.target.trim().to_string(), None, ui.auto_id_with(("text-embed", &l.target))),
        };
        let caption = format!("{name}{}", part.map(|p| format!(" › {p}")).unwrap_or_default());
        ui.horizontal(|ui| {
            if crate::text_select::link(ui, egui::Label::new(egui::RichText::new(caption).small().color(theme::palette().link))).on_hover_text("Open the file in a tab").clicked() {
                *out = Some(ReaderAction::OpenLink { target: l.target.clone(), heading: l.heading.clone(), new_tab: false, at: None });
            }
            // the source is shown, never run: a page or a script is opened by the system's program from here (EDIT-205)
            if let Embed::Code(c) = &embed {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if crate::clickable::pointer(ui.small_button("Open")).on_hover_text("Open with the system's program").clicked() {
                        *out = Some(ReaderAction::OpenInProgram(c.rel.clone()));
                    }
                });
            }
        });
        match &embed {
            Embed::Code(c) => crate::text_view::paint::code_block(ui, c, look.0 * 0.9, id),
            Embed::Notice(words) => {
                crate::text_select::label(ui, egui::Label::new(egui::RichText::new(words).color(theme::palette().link_missing)));
            }
        }
    });
    ui.add_space(6.0);
    true
}
