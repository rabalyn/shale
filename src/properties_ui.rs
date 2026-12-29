//! The front matter in the reading view (EDIT-063, EDIT-064, CFG-050): a card by the type of the
//! note, a folded line or the raw lines, with a ▸/▾ toggle for all raw properties. The model is
//! `properties`; this file only draws it.

use crate::config::PropertiesView;
use crate::people::colour::{paint, views, Colour, Surface};
use crate::properties::{self, Card, Kind, Person, PropType};
use crate::reader::ReaderAction;
use crate::theme;
use crate::vault::Vault;
use eframe::egui::{self, Align, CornerRadius, Layout, RichText, Ui};
use std::path::Path;

mod colour;
mod contact;
mod edit;
pub mod links;
pub(crate) mod offers;
pub mod waiting;
pub use edit::set_week_monday;

/// The filled, rounded box the front matter is drawn in.
fn boxed<R>(ui: &mut Ui, rel: &Path, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(crate::push_status::front::tint(ui.ctx(), rel).unwrap_or(theme::palette().bg_secondary))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// The body of a card by its kind: the header of a mail, an event, the page chip of a Word import or the
/// rows, and the tags (EDIT-062, EDIT-063).
fn card_body(ui: &mut Ui, c: &Card, vault: &Vault, rel: &Path, out: &mut Option<ReaderAction>) {
    match c.kind {
        Kind::Email => email(ui, c, vault, rel, out),
        Kind::Event => event(ui, c, vault, rel, out),
        Kind::Word => word(ui, c, vault, rel, out),
        Kind::Generic => generic(ui, c, vault, rel, out),
    }
    tags(ui, c);
}

/// Draw the front matter of `text`; `raw` are its property lines (between the two `---`).
/// `look` is the view and the most lines a card of the reading view is high before it scrolls (CFG-088).
pub fn show(ui: &mut Ui, text: &str, raw: &[&str], (view, lines): (PropertiesView, usize), vault: &Vault, rel: &Path, out: &mut Option<ReaderAction>) {
    let card = Card::parse(text);
    let view = if card.is_none() { PropertiesView::Raw } else { view };
    boxed(ui, rel, |ui| {
        let open_id = egui::Id::unique(("shale-properties-open", rel));
        let open: bool = ui.ctx().data(|d| d.get_temp(open_id)).unwrap_or(false);
        let editing = card.is_some() && view != PropertiesView::Raw && edit::is_on(ui.ctx(), rel);
        let (mut toggled, mut edit_toggled) = (false, false);
        // an edited card is as high as its rows: the menus and the add field must not scroll out of reach
        let height = (!editing).then(|| clip_height(ui, lines) - 16.0);
        // first, so that a card that is cut off by its height still shows them (NAV-085)
        waiting::rows(ui, rel, out);
        match (view, &card) {
            (PropertiesView::Raw, _) | (_, None) => raw_lines(ui, raw),
            (PropertiesView::Folded, Some(c)) => {
                ui.horizontal(|ui| {
                    toggled = toggle(ui, open);
                    let line = properties::segments(&properties::summary(text).unwrap_or_else(|| "Properties".into()));
                    out_click(out, links::show(ui, &line, theme::palette().muted, vault, rel));
                    edit_toggled = edit::toggle(ui, editing);
                });
                if editing {
                    scrolling(ui, height, rel, |ui| edit::rows(ui, c, text, vault, rel, out));
                }
            }
            (PropertiesView::Card, Some(c)) => {
                scrolling(ui, height, rel, |ui| if editing { edit::rows(ui, c, text, vault, rel, out) } else { card_body(ui, c, vault, rel, out) });
                ui.horizontal(|ui| {
                    toggled = toggle(ui, open);
                    crate::text_select::label(ui, egui::Label::new(RichText::new("All properties").small().color(theme::palette().muted)));
                    edit_toggled = edit::toggle(ui, editing);
                });
            }
        }
        if toggled {
            ui.ctx().data_mut(|d| d.insert_temp(open_id, !open));
        }
        if edit_toggled {
            edit::set_on(ui.ctx(), rel, !editing);
        }
        if open && view != PropertiesView::Raw && card.is_some() {
            ui.add_space(4.0);
            raw_lines(ui, raw);
        }
        // the other record of a contact (ZAM-066)
        contact::row(ui, text, vault, rel, out);
        colour::row(ui, text, rel, out);
    });
}

/// The card of the front matter of `text` alone, as the editor draws it for a folded front matter
/// (EDIT-081): the same body as in [`show`] without the "All properties" toggle. False, and nothing
/// drawn, when the front matter has no property and so no card.
/// A card higher than `max` (its whole height with the box's margins) scrolls inside it (EDIT-084, CFG-088).
pub fn card(ui: &mut Ui, text: &str, vault: &Vault, rel: &Path, max: Option<f32>, out: &mut Option<ReaderAction>) -> bool {
    let Some(c) = Card::parse(text) else { return false };
    let editing = edit::is_on(ui.ctx(), rel);
    boxed(ui, rel, |ui| {
        scrolling(ui, max.map(|m| m - 16.0), rel, |ui| {
            waiting::rows(ui, rel, out);
            if editing {
                edit::rows(ui, &c, text, vault, rel, out);
            } else {
                card_body(ui, &c, vault, rel, out);
            }
            contact::row(ui, text, vault, rel, out);
            colour::row(ui, text, rel, out);
            // the same toggle as the reading view's card has (EDIT-187)
            if edit::toggle(ui, editing) {
                edit::set_on(ui.ctx(), rel, !editing);
            }
        });
    });
    true
}

/// `add` in a scroll area that is at most `max` high (none: not in one). Only down and up: the rows wrap, so
/// a long list value stays readable.
fn scrolling(ui: &mut Ui, max: Option<f32>, rel: &Path, add: impl FnOnce(&mut Ui)) {
    match max {
        Some(h) => {
            egui::ScrollArea::vertical().id_salt(("card-scroll", rel)).max_height(h).auto_shrink([false, true]).show(ui, |ui| {
                ui.set_width(ui.available_width());
                add(ui);
            });
        }
        None => add(ui),
    }
}

/// How high [`card`] is when it is `width` wide: a sizing pass in an invisible child of `ui` that
/// draws nothing and takes no room. `None` when there is no card.
pub fn card_height(ui: &mut Ui, text: &str, vault: &Vault, rel: &Path, width: f32) -> Option<f32> {
    let rect = egui::Rect::from_min_size(ui.max_rect().min, egui::vec2(width, 10_000.0));
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt("card-height").max_rect(rect).sizing_pass().invisible());
    card(&mut child, text, vault, rel, None, &mut None).then(|| child.min_rect().height())
}

/// The height of a card of `lines` lines of text (the setting `properties_card_lines`, CFG-088, kept in
/// its range): the rows with the gaps between them and the box's margins.
pub fn clip_height(ui: &Ui, lines: usize) -> f32 {
    let lines = lines.clamp(*crate::config::CARD_LINES_RANGE.start(), *crate::config::CARD_LINES_RANGE.end());
    let row = ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y;
    lines as f32 * row + 16.0
}

/// The ▸/▾ button; true when it was clicked.
fn toggle(ui: &mut Ui, open: bool) -> bool {
    let r = crate::clickable::clickable(ui, egui::Label::new(RichText::new(if open { "▾" } else { "▸" }).color(theme::palette().muted)));
    r.on_hover_text(if open { "Hide all properties" } else { "Show all properties" }).clicked()
}

fn raw_lines(ui: &mut Ui, raw: &[&str]) {
    crate::text_select::label(ui, egui::Label::new(RichText::new("Properties").small().color(theme::palette().muted)));
    for l in raw {
        crate::text_select::label(ui, egui::Label::new(RichText::new(*l).monospace().color(theme::palette().text)));
    }
}

/// People of a property value: a name that is a note is a link (EDIT-064), the address is the tooltip.
fn people(ui: &mut Ui, value: &str, strong: bool, vault: &Vault, rel: &Path, out: &mut Option<ReaderAction>) {
    let list = properties::people_in(value);
    for (i, p) in list.iter().enumerate() {
        if i > 0 {
            crate::text_select::label(ui, egui::Label::new(RichText::new(",").color(theme::palette().muted)));
        }
        person(ui, p, strong, vault, rel, out);
    }
}

/// The colour of the person a value of the card names (PPL-014): by the address, else by the name or alias, else by the note the name
/// links to.
fn person_colour(p: &Person, vault: &Vault, rel: &Path) -> Colour {
    let c = views::of_person(&p.name, &p.email);
    if c.is_none() && !p.name.is_empty() {
        vault.resolve(&p.name, Some(rel)).map_or(c, |path| crate::people::colour::of_path(&path))
    } else {
        c
    }
}

/// A small dot in the colour of a person, before the name (PPL-014): one colour, or a split.
fn person_dot(ui: &mut Ui, surface: Surface) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
    paint::dot(ui.painter(), rect.center(), 4.0, surface);
}

fn person(ui: &mut Ui, p: &Person, strong: bool, vault: &Vault, rel: &Path, out: &mut Option<ReaderAction>) {
    let known = !p.name.is_empty() && vault.exists(&p.name, Some(rel));
    let colour = person_colour(p, vault, rel);
    let mut t = RichText::new(p.label());
    t = if let Some(c) = views::text(&colour) {
        // the colour of the person (PPL-014), where a link takes the link colour otherwise
        t.color(c)
    } else if known {
        t.color(theme::palette().link)
    } else if strong {
        t.color(theme::palette().text_strong)
    } else {
        t.color(theme::palette().text)
    };
    if strong {
        t = t.strong();
    }
    if let Some(s) = views::surface(&colour) {
        person_dot(ui, s);
    }
    let mut r = if known { crate::text_select::link(ui, egui::Label::new(t)) } else { crate::text_select::label(ui, egui::Label::new(t)) };
    if !p.email.is_empty() {
        r = r.on_hover_text(&p.email);
    }
    if known && (r.clicked() || r.middle_clicked()) {
        *out = Some(ReaderAction::OpenLink { target: p.name.clone(), heading: None, new_tab: r.middle_clicked() || ui.input(|i| i.modifiers.command), at: None });
    }
}

/// A date of a card (EDIT-108): `text` is drawn as a link that shows the day of `stamp`
/// (`2026-11-12 14:30`) in the calendar; a stamp that is no date is plain text.
fn date(ui: &mut Ui, text: &str, stamp: &str, strong: bool, out: &mut Option<ReaderAction>) {
    let Some(day) = crate::time::parse_ymd(properties::date_part(stamp)) else {
        let t = RichText::new(text);
        crate::text_select::label(ui, egui::Label::new(if strong { t.strong().color(theme::palette().text_strong) } else { t.color(theme::palette().muted) }));
        return;
    };
    let mut t = RichText::new(text).color(theme::palette().link);
    if strong {
        t = t.strong();
    }
    let r = crate::text_select::link(ui, egui::Label::new(t)).on_hover_text("Show this day in the calendar");
    if r.clicked() {
        *out = Some(ReaderAction::OpenDay(day));
    }
}

fn muted(ui: &mut Ui, text: &str) {
    crate::text_select::label(ui, egui::Label::new(RichText::new(text).color(theme::palette().muted)));
}

/// A row of people after a muted word: `to Bob, Carol`.
fn people_row(ui: &mut Ui, word: &str, value: &str, vault: &Vault, rel: &Path, out: &mut Option<ReaderAction>) {
    ui.horizontal_wrapped(|ui| {
        muted(ui, word);
        people(ui, value, false, vault, rel, out);
    });
}

fn email(ui: &mut Ui, c: &Card, vault: &Vault, rel: &Path, out: &mut Option<ReaderAction>) {
    ui.horizontal(|ui| {
        if let Some(f) = c.get("from") {
            people(ui, f, true, vault, rel, out);
        }
        if let Some(d) = c.get("date") {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| date(ui, d, d, false, out));
        }
    });
    if let Some(t) = c.get("to") {
        people_row(ui, "to", t, vault, rel, out);
    }
    if let Some(t) = c.get("cc") {
        people_row(ui, "cc", t, vault, rel, out);
    }
    if let Some(s) = c.get("subject") {
        text_value(ui, s, vault, rel, out);
    }
}

/// A small rounded badge.
fn chip(ui: &mut Ui, text: &str, fg: egui::Color32, bg: egui::Color32) {
    egui::Frame::new().fill(bg).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(7, 1)).show(ui, |ui| {
        crate::text_select::label(ui, egui::Label::new(RichText::new(text).small().color(fg)));
    });
}

fn tags(ui: &mut Ui, c: &Card) {
    let tags = c.tags();
    if tags.is_empty() {
        return;
    }
    ui.add_space(2.0);
    ui.horizontal_wrapped(|ui| {
        for t in tags {
            chip(ui, &format!("#{t}"), theme::palette().tag, theme::palette().tag_bg);
        }
    });
}

fn event(ui: &mut Ui, c: &Card, vault: &Vault, rel: &Path, out: &mut Option<ReaderAction>) {
    ui.horizontal_wrapped(|ui| {
        if let Some(w) = c.when() {
            date(ui, &w, c.get("start").unwrap_or_default(), true, out);
        }
        if let Some(r) = c.get("repeats") {
            chip(ui, &format!("repeats {r}"), theme::palette().text, theme::palette().bg_hover);
        }
    });
    if let Some(l) = c.get("location") {
        ui.horizontal_wrapped(|ui| {
            muted(ui, "at");
            out_click(out, links::show(ui, &properties::segments(l), theme::palette().text, vault, rel));
        });
    }
    for (word, key) in [("organizer", "organizer"), ("with", "attendees")] {
        let vals = c.values(key).join(", ");
        if !vals.trim().is_empty() {
            people_row(ui, word, &vals, vault, rel, out);
        }
    }
    if let Some(cal) = c.get("calendar") {
        crate::text_select::label(ui, egui::Label::new(RichText::new(cal).small().color(theme::palette().muted)));
    }
}

fn word(ui: &mut Ui, c: &Card, vault: &Vault, rel: &Path, out: &mut Option<ReaderAction>) {
    ui.horizontal_wrapped(|ui| {
        muted(ui, "Word document");
        if let Some(p) = c.page_chip() {
            chip(ui, &p, theme::palette().text, theme::palette().bg_hover);
        }
    });
    rows(ui, c, vault, rel, out);
}

fn generic(ui: &mut Ui, c: &Card, vault: &Vault, rel: &Path, out: &mut Option<ReaderAction>) {
    rows(ui, c, vault, rel, out);
}

/// The rows of a card; a checkbox is drawn as a box, ticked or not (EDIT-178).
fn rows(ui: &mut Ui, c: &Card, vault: &Vault, rel: &Path, out: &mut Option<ReaderAction>) {
    for (k, v) in c.rows() {
        let shown = match (c.type_of(&k, &vault.prop_types), v.as_str()) {
            (PropType::Checkbox, "true") => "☑",
            (PropType::Checkbox, "false") => "☐",
            _ => v.as_str(),
        };
        if PERSON_KEYS.contains(&k.as_str()) && properties::people_in(shown).iter().any(|p| !person_colour(p, vault, rel).is_none()) {
            people_row(ui, &format!("{k}:"), shown, vault, rel, out);
        } else {
            row(ui, &k, shown, vault, rel, out);
        }
    }
}

/// The keys of a card whose values are people (PPL-014): a row of one of them with a coloured person is drawn person by person.
const PERSON_KEYS: [&str; 8] = ["from", "to", "cc", "organizer", "attendees", "customer", "owner", "people"];

/// A `key: value` row; links in the value are links (EDIT-218).
fn row(ui: &mut Ui, key: &str, value: &str, vault: &Vault, rel: &Path, out: &mut Option<ReaderAction>) {
    ui.horizontal_wrapped(|ui| {
        crate::text_select::label(ui, egui::Label::new(RichText::new(format!("{key}:")).color(theme::palette().muted)));
        out_click(out, links::show(ui, &properties::segments(value), theme::palette().text, vault, rel));
    });
}

/// A value on a line of its own: a label, or a wrapped line when it holds links (EDIT-218).
fn text_value(ui: &mut Ui, value: &str, vault: &Vault, rel: &Path, out: &mut Option<ReaderAction>) {
    let segments = properties::segments(value);
    if segments.iter().all(|s| matches!(s, properties::Segment::Text(_))) {
        crate::text_select::label(ui, egui::Label::new(RichText::new(value).color(theme::palette().text)));
    } else {
        ui.horizontal_wrapped(|ui| out_click(out, links::show(ui, &segments, theme::palette().text, vault, rel)));
    }
}

/// A click on a link of a value is the action of the reading view.
fn out_click(out: &mut Option<ReaderAction>, click: Option<links::Click>) {
    if let Some(c) = click {
        *out = Some(c.into());
    }
}
