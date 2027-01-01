//! The colours of the kinds of cable on the page Drawings (CFG-101): a row for each group with its colour by name or of the person's
//! own, the shades it gives on both canvases, the groups that look alike, and the way back to the default colours.

use crate::clickable::{pointer, ComboBoxPointer};
use crate::config::InterfaceCfg;
use crate::draw_editor::group_name;
use crate::i18n::{tr, tr_args};
use crate::shapes::{alike_groups, cable_bases, cable_palette, hue_places, ChosenHue, HueGroup, COLOUR_NAMES, GROUPS};
use crate::theme;
use eframe::egui::{self, Color32, Id, Key, Modifiers, Ui};
use std::sync::Arc;

/// What the page shows of the base colours, worked out when they change.
#[derive(Clone)]
struct Shown {
    bases: [[u8; 3]; 9],
    palette: Arc<Vec<[[u8; 3]; 2]>>,
    alike: Arc<Vec<(HueGroup, HueGroup)>>,
}

fn shown(ctx: &egui::Context, bases: [[u8; 3]; 9]) -> Shown {
    let id = Id::unique("cable-hues-shown");
    if let Some(shown) = ctx.data(|d| d.get_temp::<Shown>(id)).filter(|s| s.bases == bases) {
        return shown;
    }
    let palette = cable_palette(&bases);
    let shown = Shown { bases, alike: Arc::new(alike_groups(&palette)), palette: Arc::new(palette) };
    ctx.data_mut(|d| d.insert_temp(id, shown.clone()));
    shown
}

/// The name of the generic colour at `place` of [`COLOUR_NAMES`].
fn colour_name(place: usize) -> String {
    match place {
        0 => tr("cable-colour-red"),
        1 => tr("cable-colour-orange"),
        2 => tr("cable-colour-green"),
        3 => tr("cable-colour-cyan"),
        4 => tr("cable-colour-blue"),
        5 => tr("cable-colour-violet"),
        6 => tr("cable-colour-yellow"),
        7 => tr("cable-colour-brown"),
        _ => tr("cable-colour-grey"),
    }
}

/// The rows of the groups, the hints and the button back to the defaults; whether a setting changed.
pub(super) fn cable_colour_rows(ui: &mut Ui, cfg: &mut InterfaceCfg) -> bool {
    ui.label(tr("cable-hues-title"));
    let look = shown(ui.ctx(), cable_bases(|id| cfg.cable_hue(id)));
    let mut changed = false;
    for group in GROUPS {
        changed |= row(ui, cfg, group, &look.palette);
    }
    for (first, second) in look.alike.iter() {
        let names = [group_name(*first), group_name(*second)];
        let hint = tr_args("cable-hues-alike", &[("first", names[0].as_str()), ("second", names[1].as_str())]);
        theme::prose(ui, egui::RichText::new(hint).color(theme::palette().muted));
    }
    changed | reset(ui, cfg)
}

/// One group: its name, the choice, for an own colour its button and field, and the shades.
fn row(ui: &mut Ui, cfg: &mut InterfaceCfg, group: HueGroup, palette: &[[[u8; 3]; 2]]) -> bool {
    let chosen = ChosenHue::of(group, cfg.cable_hue(group.id()));
    let new = ui
        .horizontal_wrapped(|ui| {
            let name = ui.label(group_name(group));
            let mut new = choice(ui, group, chosen, name.id);
            if let ChosenHue::Own(rgb) = chosen {
                new = own(ui, group, rgb, name.id).or(new);
            }
            for dark in [false, true] {
                samples(ui, &palette[hue_places(group)], dark);
            }
            new
        })
        .inner;
    let Some(new) = new.filter(|new| *new != chosen) else { return false };
    cfg.set_cable_hue(group.id(), (new != ChosenHue::default_of(group)).then(|| new.text()));
    true
}

/// The box of the nine colours by name and "Own colour…"; what was picked in it.
fn choice(ui: &mut Ui, group: HueGroup, chosen: ChosenHue, label: Id) -> Option<ChosenHue> {
    let text = match chosen {
        ChosenHue::Named(place) => colour_name(place),
        ChosenHue::Own(_) => tr("cable-hues-own"),
    };
    let mut picked = None;
    let shown = egui::ComboBox::from_id_salt(("cable-hue", group.id())).selected_text(text).height(420.0).show_pointer(ui, |ui| {
        for place in 0..COLOUR_NAMES.len() {
            if pointer(ui.selectable_label(chosen == ChosenHue::Named(place), colour_name(place))).clicked() {
                picked = Some(ChosenHue::Named(place));
            }
        }
        let own = matches!(chosen, ChosenHue::Own(_));
        if pointer(ui.selectable_label(own, tr("cable-hues-own"))).clicked() {
            picked = Some(ChosenHue::Own(chosen.rgb()));
        }
    });
    shown.response.labelled_by(label);
    picked
}

/// The colour button and the field for `#rrggbb` of an own colour; what was chosen with one of them.
fn own(ui: &mut Ui, group: HueGroup, rgb: [u8; 3], label: Id) -> Option<ChosenHue> {
    let mut picked = rgb;
    if ui.color_edit_button_srgb(&mut picked).labelled_by(label).changed() {
        return Some(ChosenHue::Own(picked));
    }
    hex_field(ui, group, ChosenHue::Own(rgb).text(), label)
}

/// The field to type or paste `#rrggbb` (the `#` may be left out). What is typed counts when the field is left; Esc takes it
/// back, and what is no colour changes nothing.
fn hex_field(ui: &mut Ui, group: HueGroup, current: String, label: Id) -> Option<ChosenHue> {
    let id = Id::unique(("cable-hex", group.id()));
    let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or(current);
    let field = ui.add(egui::TextEdit::singleline(&mut text).id(id).char_limit(16).desired_width(80.0)).labelled_by(label);
    if field.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
        return None;
    }
    ui.data_mut(|d| d.remove::<String>(id));
    // (the Esc that left the field must not close Settings too)
    if !field.lost_focus() || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        return None;
    }
    let text = text.trim();
    ChosenHue::read(&format!("#{}", text.strip_prefix('#').unwrap_or(text)))
}

/// The shades of a group as they are on one canvas.
fn samples(ui: &mut Ui, shades: &[[[u8; 3]; 2]], dark: bool) {
    const SIDE: f32 = 10.0;
    const GAP: f32 = 3.0;
    let size = egui::vec2(GAP + shades.len() as f32 * (SIDE + GAP), SIDE + 2.0 * GAP);
    let (area, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(area, 3.0, crate::diagram_canvas::canvas_background(dark));
    for (n, shade) in shades.iter().enumerate() {
        let [r, g, b] = shade[usize::from(dark)];
        let at = area.min + egui::vec2(GAP + n as f32 * (SIDE + GAP), GAP);
        ui.painter().rect_filled(egui::Rect::from_min_size(at, egui::Vec2::splat(SIDE)), 2.0, Color32::from_rgb(r, g, b));
    }
    response.on_hover_text(if dark { tr("cable-hues-on-dark") } else { tr("cable-hues-on-light") });
}

/// "Reset colours": every group has its default again; entries this version cannot read stay.
fn reset(ui: &mut Ui, cfg: &mut InterfaceCfg) -> bool {
    let differs = GROUPS.iter().any(|g| ChosenHue::of(*g, cfg.cable_hue(g.id())) != ChosenHue::default_of(*g));
    let clicked = ui
        .horizontal_wrapped(|ui| {
            let clicked = pointer(ui.add_enabled(differs, egui::Button::new(tr("cable-hues-reset")))).clicked();
            // the reason is a line of its own: a greyed button's hover text is not reached by keys
            if !differs {
                ui.label(egui::RichText::new(tr("cable-hues-reset-none")).color(theme::palette().muted));
            }
            clicked
        })
        .inner;
    if !clicked {
        return false;
    }
    for group in GROUPS {
        if cfg.cable_hue(group.id()).is_some_and(|t| ChosenHue::read(t).is_some()) {
            cfg.set_cable_hue(group.id(), None);
        }
    }
    true
}
