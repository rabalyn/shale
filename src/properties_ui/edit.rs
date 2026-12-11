//! The edited card (EDIT-180, ADR-0051): each row of the front matter as the widget of its type. A change is a
//! [`ReaderAction::SetProperty`]; the window writes it into the note. The card keeps no value of its own beyond the
//! text a field holds while it has the focus.

use crate::properties::{self, Card, PropType, Value};
use crate::reader::ReaderAction;
use crate::theme;
use crate::vault::Vault;
use eframe::egui::{self, CornerRadius, Id, Key, RichText, Ui};
use std::path::Path;

/// Whether the card of the note `rel` is being edited (not saved, per note).
pub fn is_on(ctx: &egui::Context, rel: &Path) -> bool {
    ctx.data(|d| d.get_temp(open_id(rel))).unwrap_or(false)
}

pub fn set_on(ctx: &egui::Context, rel: &Path, on: bool) {
    ctx.data_mut(|d| d.insert_temp(open_id(rel), on));
}

fn open_id(rel: &Path) -> Id {
    Id::unique(("shale-properties-edit", rel))
}

/// The "Edit" / "Done" button of a card; true when it was clicked.
pub fn toggle(ui: &mut Ui, on: bool) -> bool {
    let t = RichText::new(if on { "Done" } else { "Edit" }).small().color(theme::palette().muted);
    let r = crate::clickable::clickable(ui, egui::Label::new(t));
    r.on_hover_text(if on { "Stop editing the properties" } else { "Edit the properties" }).clicked()
}

fn set(key: &str, value: Value) -> Option<ReaderAction> {
    Some(ReaderAction::SetProperty { key: key.to_string(), value })
}

/// The rows of `c` as widgets. `text` is the note, which says which rows may be changed (a text block or a nested
/// map is shown and left alone).
pub fn rows(ui: &mut Ui, c: &Card, text: &str, vault: &Vault, rel: &Path, out: &mut Option<ReaderAction>) {
    for (key, values, plain) in c.edit_rows() {
        let ty = c.type_of(key, &vault.prop_types);
        // text that is not one plain string (a list under a declared text type) is not flattened
        let free = properties::editable(text, key) && (ty != PropType::Text || plain || values.is_empty());
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{key}:")).color(theme::palette().muted));
            let one = values.first().map_or("", |v| v.trim());
            let action = match ty {
                _ if !free => read_only(ui, values),
                PropType::Checkbox => checkbox(ui, key, one == "true"),
                PropType::Number => field(ui, rel, key, one, number_or_blank).and_then(|n| set(key, if n.is_empty() { Value::Raw(n) } else { Value::Number(n) })),
                PropType::Text => field(ui, rel, key, one, |_| true).and_then(|t| set(key, Value::Text(t))),
                PropType::List => list(ui, rel, key, values),
                PropType::Date => date(ui, rel, key, one),
                PropType::DateTime => date_time(ui, rel, key, one),
            };
            if action.is_some() {
                *out = action;
            }
            if let Some(a) = type_button(ui, key, vault.prop_types.get(key).unwrap_or(ty), vault.prop_types.by_obsidian(key)).or_else(|| delete_menu(ui, key)) {
                *out = Some(a);
            }
            // a value that does not read as the type of its row stays as written (a type change converts only what is
            // safe, EDIT-182): the row says why
            if let Some(declared) = vault.prop_types.get(key).filter(|d| *d != ty) {
                if let properties::Conversion::Left(why) = properties::convert(values, plain, declared) {
                    ui.label(RichText::new(why).small().color(theme::palette().muted));
                }
            }
        });
    }
    let present: Vec<&str> = c.edit_rows().map(|(k, _, _)| k).collect();
    add_property(ui, vault, rel, &present, out);
}

/// The button with the type of a row, which opens the six types (EDIT-182). A name that Obsidian's `types.json` types
/// cannot be typed here.
fn type_button(ui: &mut Ui, key: &str, ty: PropType, by_obsidian: bool) -> Option<ReaderAction> {
    let mut chosen = None;
    let r = ui.menu_button(RichText::new(ty.label()).small().color(theme::palette().muted), |ui| {
        for t in PropType::ALL {
            if ui.add_enabled(!by_obsidian, egui::Button::selectable(t == ty, t.label())).clicked() {
                chosen = Some(ReaderAction::DeclareType { key: key.to_string(), ty: t });
                ui.close();
            }
        }
    });
    r.response.on_hover_text(if by_obsidian { "Typed by .obsidian/types.json, which Shale does not change" } else { "The type of this property" });
    chosen
}

/// The menu of a row: delete the property (EDIT-182).
fn delete_menu(ui: &mut Ui, key: &str) -> Option<ReaderAction> {
    let mut gone = None;
    ui.menu_button(RichText::new("⋯").color(theme::palette().muted), |ui| {
        if ui.button("Delete property").clicked() {
            gone = Some(ReaderAction::RemoveProperty(key.to_string()));
            ui.close();
        }
    })
    .response
    .on_hover_text("More");
    gone
}

/// **Add property** (EDIT-182): a name field that completes from the names the notes of the vault use, the type, and the
/// button. Enter in the field adds as the button does.
fn add_property(ui: &mut Ui, vault: &Vault, rel: &Path, present: &[&str], out: &mut Option<ReaderAction>) {
    let name_id = Id::unique((ui.scope_id(), "shale-property-new", rel));
    let type_id = Id::unique((ui.scope_id(), "shale-property-new-type", rel));
    let names_id = Id::unique((ui.scope_id(), "shale-property-names", rel));
    ui.horizontal_wrapped(|ui| {
        let mut name: String = ui.ctx().data(|d| d.get_temp(name_id)).unwrap_or_default();
        let mut chosen: PropType = ui.ctx().data(|d| d.get_temp(type_id)).unwrap_or(PropType::Text);
        let r = ui.add(egui::TextEdit::singleline(&mut name).id(name_id).hint_text("Add property").desired_width(140.0));
        // the names of the vault: gathered once while the field is in use
        let active = r.has_focus() || !name.trim().is_empty();
        let names: std::sync::Arc<Vec<String>> = if active {
            let cached: Option<std::sync::Arc<Vec<String>>> = ui.ctx().data(|d| d.get_temp(names_id));
            cached.unwrap_or_else(|| {
                let names = std::sync::Arc::new(properties::names_in(vault.notes.values().map(|n| n.text.as_str())));
                ui.ctx().data_mut(|d| d.insert_temp(names_id, names.clone()));
                names
            })
        } else {
            ui.ctx().data_mut(|d| d.remove_temp::<std::sync::Arc<Vec<String>>>(names_id));
            Default::default()
        };
        let typed = name.trim().to_lowercase();
        let ok = properties::valid_name(&name, present);
        if active {
            for n in names.iter().filter(|n| !present.contains(&n.as_str()) && n.contains(&typed) && **n != typed).take(5) {
                if crate::clickable::clickable(ui, egui::Label::new(RichText::new(n).small().color(theme::palette().tag))).on_hover_text("Use this name").clicked() {
                    name = n.clone();
                }
            }
        }
        // a name that has a type takes it
        let declared = vault.prop_types.get(&typed);
        let ty = declared.unwrap_or(chosen);
        ui.add_enabled_ui(declared.is_none(), |ui| {
            egui::ComboBox::from_id_salt(type_id).selected_text(ty.label()).width(110.0).show_ui(ui, |ui| {
                for t in PropType::ALL {
                    ui.selectable_value(&mut chosen, t, t.label());
                }
            });
        });
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let add = ui.add_enabled(ok, egui::Button::new("Add")).clicked() || (enter && ok);
        if add {
            *out = Some(ReaderAction::AddProperty { key: name.trim().to_string(), ty });
            name.clear();
        }
        ui.ctx().data_mut(|d| {
            d.insert_temp(type_id, chosen);
            if name.is_empty() {
                d.remove_temp::<String>(name_id);
            } else {
                d.insert_temp(name_id, name);
            }
        });
    });
}

/// The setting "weeks start on Monday", for the month picker: the window sets it each frame.
pub fn set_week_monday(ctx: &egui::Context, monday: bool) {
    ctx.data_mut(|d| d.insert_temp(Id::unique("shale-properties-week-monday"), monday));
}

fn week_monday(ui: &Ui) -> bool {
    ui.ctx().data(|d| d.get_temp(Id::unique("shale-properties-week-monday"))).unwrap_or(true)
}

/// A date: an ISO field (`2026-11-12`; what is no date is not written) and the month picker of the calendar.
fn date(ui: &mut Ui, rel: &Path, key: &str, current: &str) -> Option<ReaderAction> {
    let typed = field(ui, rel, key, current, |d| d.is_empty() || properties::is_date(d)).map(|d| if d.is_empty() { Value::Raw(d) } else { Value::Date(d) });
    let mut picked = current.to_string();
    let monday = week_monday(ui);
    let chose = crate::calendar::dialog::date_picker(ui, &format!("prop-{key}"), &mut picked, monday, &mut Vec::new());
    typed.or_else(|| chose.then_some(Value::Date(picked))).and_then(|v| set(key, v))
}

/// A date and time: the date as in [`date`], and a time field (`14:30`, with seconds and a zone when the property
/// has them). What is written is `2026-11-12T14:30`.
fn date_time(ui: &mut Ui, rel: &Path, key: &str, current: &str) -> Option<ReaderAction> {
    let (day, clock) = current.split_once(['T', ' ']).unwrap_or((current, "00:00"));
    let joined = |day: &str, clock: &str| Value::DateTime(format!("{day}T{clock}"));
    let typed_day = field(ui, rel, key, day, properties::is_date).map(|d| joined(&d, clock));
    let mut picked = day.to_string();
    let monday = week_monday(ui);
    let chose = crate::calendar::dialog::date_picker(ui, &format!("prop-{key}"), &mut picked, monday, &mut Vec::new());
    let typed_clock = field(ui, rel, &format!("{key}#time"), clock, |t| properties::is_datetime(&format!("{day}T{t}"))).map(|t| joined(day, &t));
    typed_day.or_else(|| chose.then(|| joined(&picked, clock))).or(typed_clock).and_then(|v| set(key, v))
}

fn number_or_blank(s: &str) -> bool {
    s.is_empty() || properties::is_number(s)
}

fn read_only(ui: &mut Ui, values: &[String]) -> Option<ReaderAction> {
    ui.label(RichText::new(values.join(", ")).color(theme::palette().text));
    None
}

fn checkbox(ui: &mut Ui, key: &str, mut on: bool) -> Option<ReaderAction> {
    let r = ui.add(egui::Checkbox::without_text(&mut on));
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, key));
    r.changed().then(|| set(key, Value::Checkbox(on))).flatten()
}

/// A one-line field: it shows `current` until it has the focus, and gives back what was typed when it loses it (Enter
/// or a click elsewhere) and `valid` accepts it and it is not what the property holds. Escape drops the typing.
pub(super) fn field(ui: &mut Ui, rel: &Path, key: &str, current: &str, valid: impl Fn(&str) -> bool) -> Option<String> {
    let id = Id::unique((ui.scope_id(), "shale-property-field", rel, key));
    let mut buf: String = ui.ctx().data(|d| d.get_temp(id)).unwrap_or_else(|| current.to_string());
    let r = ui.add(egui::TextEdit::singleline(&mut buf).id(id).desired_width(160.0));
    let escaped = (r.has_focus() || r.lost_focus()) && ui.input(|i| i.key_pressed(Key::Escape));
    if r.lost_focus() || escaped {
        ui.ctx().data_mut(|d| d.remove_temp::<String>(id));
        if escaped {
            r.surrender_focus();
            return None;
        }
        let buf = buf.trim().to_string();
        return (buf != current && valid(&buf)).then_some(buf);
    }
    if r.has_focus() || r.changed() {
        ui.ctx().data_mut(|d| d.insert_temp(id, buf));
    }
    None
}

/// Chips with a ✕ each and a field to add one: Enter or a comma adds, Backspace in the empty field takes the last
/// one back.
fn list(ui: &mut Ui, rel: &Path, key: &str, values: &[String]) -> Option<ReaderAction> {
    let items: Vec<String> = values.iter().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).collect();
    let mut out = None;
    for (i, item) in items.iter().enumerate() {
        let gone = egui::Frame::new()
            .fill(theme::palette().tag_bg)
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(7, 1))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(item).small().color(theme::palette().tag));
                    crate::clickable::clickable(ui, egui::Label::new(RichText::new("✕").small().color(theme::palette().muted))).on_hover_text("Remove").clicked()
                })
                .inner
            })
            .inner;
        if gone {
            let mut rest = items.clone();
            rest.remove(i);
            out = set(key, Value::List(rest));
        }
    }
    let id = Id::unique((ui.scope_id(), "shale-property-add", rel, key));
    let mut buf: String = ui.ctx().data(|d| d.get_temp(id)).unwrap_or_default();
    let was_empty = buf.is_empty();
    let r = ui.add(egui::TextEdit::singleline(&mut buf).id(id).hint_text("add").desired_width(80.0));
    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let escaped = (r.has_focus() || r.lost_focus()) && ui.input(|i| i.key_pressed(Key::Escape));
    let backspace = r.has_focus() && was_empty && buf.is_empty() && ui.input(|i| i.key_pressed(Key::Backspace));
    // a comma ends an item as Enter does
    let ended = buf.contains(',') || enter || r.lost_focus();
    if escaped {
        buf.clear();
        r.surrender_focus();
    } else if ended {
        let mut next = items.clone();
        for new in buf.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            if !next.iter().any(|i| i == new) {
                next.push(new.to_string());
            }
        }
        buf.clear();
        if next != items {
            out = set(key, Value::List(next));
        }
        if enter || r.has_focus() {
            r.request_focus();
        }
    } else if backspace && !items.is_empty() {
        out = set(key, Value::List(items[..items.len() - 1].to_vec()));
    }
    ui.ctx().data_mut(|d| {
        if buf.is_empty() {
            d.remove_temp::<String>(id);
        } else {
            d.insert_temp(id, buf);
        }
    });
    out
}
