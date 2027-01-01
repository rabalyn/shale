//! The colour row of the contact card (PPL-012, ADR-0070): under the properties of a person note, the 12 swatches of the palette, "Automatic"
//! (takes the key away), a field for a name or `#rrggbb`, and the colour as it resolves with where it comes from. A click or Enter is a
//! [`ReaderAction::SetProperty`] or [`ReaderAction::RemoveProperty`] of the key `colour` and nothing else; the window writes it into the
//! note (EDIT-180). The note's own text is the source: nothing is stored here.

use super::edit;
use crate::people::colour::{self, paint, palette, Hue, Mode, Own, Source};
use crate::properties::Value;
use crate::reader::ReaderAction;
use crate::theme;
use eframe::egui::{self, vec2, RichText, Sense, Stroke, StrokeKind, Ui};
use std::path::Path;

/// The key Shale writes (PPL-005).
const KEY: &str = colour::KEYS[0];

/// The colour row for the note `rel` with this `text`; nothing for a note that is no person note (PPL-004).
pub(super) fn row(ui: &mut Ui, text: &str, rel: &Path, out: &mut Option<ReaderAction>) {
    if !colour::is_person_note(rel) {
        return;
    }
    let p = theme::palette();
    let own = colour::own_of(text);
    let held = colour::own_entry(text);
    let chosen = match &own {
        Own::Is(h) => Some(*h),
        _ => None,
    };
    ui.horizontal_wrapped(|ui| {
        crate::text_select::label(ui, egui::Label::new(RichText::new("colour:").color(p.muted)));
        for i in 0..palette::NAMES.len() {
            let hue = Hue::Named(i as u8);
            let (rect, r) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
            crate::clickable::focus_ring(ui, &r);
            ui.painter().rect_filled(rect, 4.0, hue.surface(&p));
            if chosen == Some(hue) {
                ui.painter().rect_stroke(rect.expand(2.0), 5.0, Stroke::new(1.5, p.text), StrokeKind::Outside);
            }
            if r.on_hover_text(palette::NAMES[i]).clicked() {
                *out = Some(ReaderAction::SetProperty { key: KEY.to_string(), value: Value::Text(hue.name()) });
            }
        }
        let automatic = ui.add_enabled(held.is_some(), egui::Button::new(RichText::new("Automatic"))).on_hover_text("Take the colour key away: the colour comes from the group or the count of the last 90 days");
        if let (true, Some((key, _))) = (automatic.clicked(), &held) {
            *out = Some(ReaderAction::RemoveProperty((*key).to_string()));
        }
        let shown = held.as_ref().map_or("", |(_, v)| v.as_str());
        if let Some(typed) = edit::field(ui, rel, "colour-own", shown, |s| Hue::parse(s).is_some()) {
            if let Some(hue) = Hue::parse(&typed) {
                *out = Some(ReaderAction::SetProperty { key: KEY.to_string(), value: Value::Text(hue.name()) });
            }
        }
    });
    if let Own::Invalid(v) = &own {
        theme::problem(ui, format!("\u{201c}{v}\u{201d} is neither a colour of the palette nor #rrggbb, so it is ignored."));
    }
    ui.horizontal(|ui| {
        crate::text_select::label(ui, egui::Label::new(RichText::new("shown as:").color(p.muted)));
        if colour::mode() == Mode::Off {
            crate::text_select::label(ui, egui::Label::new(RichText::new("person colours are off in this vault").color(p.muted)));
            return;
        }
        let resolved = colour::of_path(rel);
        let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        match resolved.surface(&p) {
            Some(s) => paint::dot(ui.painter(), rect.center(), 6.5, s),
            None => {
                ui.painter().circle_stroke(rect.center(), 6.0, Stroke::new(1.0, p.muted));
            }
        }
        let name = resolved.one().map(|h| format!(" ({})", h.name())).unwrap_or_default();
        let both = if resolved.group.is_some() && resolved.personal().is_some() { ", split with the colour of the group" } else { "" };
        let label = format!("{}{name}{both}", resolved.source().label());
        let text = RichText::new(label);
        let text = match resolved.text(&p) {
            Some(c) if resolved.source() != Source::None => text.color(c),
            _ => text.color(p.muted),
        };
        crate::text_select::label(ui, egui::Label::new(text));
    });
}
