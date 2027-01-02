//! The edited card (EDIT-180, ADR-0051): each row of the front matter as the widget of its type. A change is a
//! [`ReaderAction::SetProperty`]; the window writes it into the note. The card keeps no value of its own beyond the
//! text a field holds while it has the focus.

use super::offers;
use crate::clickable::ComboBoxPointer;
use crate::i18n::tr_args;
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
    let t = RichText::new(if on { "Done" } else { "Edit" }).color(theme::palette().muted);
    let r = crate::clickable::clickable(ui, egui::Label::new(t));
    r.on_hover_text(if on { "Stop editing the properties" } else { "Edit the properties" }).clicked()
}

fn set(key: &str, value: Value) -> Option<ReaderAction> {
    Some(ReaderAction::SetProperty { key: key.to_string(), value })
}

/// The rows of `c` as widgets. `text` is the note, which says which rows may be changed (a text block or a nested
/// map is shown and left alone).
pub fn rows(ui: &mut Ui, c: &Card, text: &str, vault: &Vault, rel: &Path, out: &mut Option<ReaderAction>) {
    offers::open(ui, rel, text);
    for (key, values, plain) in c.edit_rows() {
        let mut ty = c.type_of(key, &vault.prop_types);
        // text that is not one plain string (a list under a declared text type) is not flattened
        let free = properties::editable(text, key) && (ty != PropType::Text || plain || values.is_empty());
        if ty == PropType::Text && offers::many(ui, rel, key) {
            ty = PropType::List;
        }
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
                    ui.label(RichText::new(why).color(theme::palette().muted));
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
    let r = ui.menu_button(RichText::new(ty.label()).color(theme::palette().muted), |ui| {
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
    ui.horizontal_wrapped(|ui| {
        let mut name: String = ui.ctx().data(|d| d.get_temp(name_id)).unwrap_or_default();
        let mut chosen: PropType = ui.ctx().data(|d| d.get_temp(type_id)).unwrap_or(PropType::Text);
        let r = ui.add(egui::TextEdit::singleline(&mut name).id(name_id).hint_text("Add property").desired_width(140.0));
        let active = r.has_focus() || !name.trim().is_empty() || offers::held(ui, name_id);
        if let Some(n) = offers::names(ui, name_id, active, rel, &name) {
            name = n;
        }
        let typed = name.trim().to_lowercase();
        let ok = properties::valid_name(&name, present);
        // a name that has a type takes it
        let declared = vault.prop_types.get(&typed);
        let ty = declared.unwrap_or(chosen);
        ui.add_enabled_ui(declared.is_none(), |ui| {
            egui::ComboBox::from_id_salt(type_id).selected_text(ty.label()).width(110.0).show_pointer(ui, |ui| {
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

/// What a one-line field holds while it is typed in: the text, what the property held when the typing began, and the other value the
/// person was shown beside the text since the field was left.
#[derive(Clone, Default)]
struct Typed {
    from: String,
    text: String,
    seen: Option<String>,
}

/// A one-line field: it shows `current` until it has the focus, and gives back what was typed when it loses it (Enter
/// or a click elsewhere) and `valid` accepts it and it is not what the property holds. Escape drops the typing. When the property changed
/// meanwhile (a sync, another tab), a field nobody typed in shows the new value, and typed text is not written over it: it stays in the field
/// with the value the property has now beside it, and going into the field and leaving it once more writes it (EDIT-510).
pub(super) fn field(ui: &mut Ui, rel: &Path, key: &str, current: &str, valid: impl Fn(&str) -> bool) -> Option<String> {
    let id = Id::unique((ui.scope_id(), "shale-property-field", rel, key));
    let kept: Option<Typed> = ui.ctx().data(|d| d.get_temp(id));
    let Typed { mut from, text: mut buf, mut seen } = kept.filter(|t| t.text != t.from || t.seen.is_some()).unwrap_or_else(|| Typed { from: current.to_string(), text: current.to_string(), seen: None });
    let before = buf.clone();
    let r = ui.add(egui::TextEdit::singleline(&mut buf).id(id).desired_width(160.0));
    let held = offers::held(ui, id);
    let keep = |ui: &Ui, from: &str, text: String, seen: Option<String>| ui.ctx().data_mut(|d| d.insert_temp(id, Typed { from: from.to_string(), text, seen }));
    if !r.has_focus() && !r.lost_focus() && !held && before != current {
        ui.label(RichText::new(tr_args("property-changed-meanwhile", &[("value", current)])).color(theme::palette().muted));
        if seen.as_deref() != Some(current) {
            seen = Some(current.to_string());
            keep(ui, &from, before, seen.clone());
        }
    }
    // only a field gone into again goes on from the value shown beside it: egui says for two frames that a field was left
    if r.has_focus() {
        from = seen.take().unwrap_or(from);
    }
    let forget = |ui: &Ui| ui.ctx().data_mut(|d| d.remove_temp::<Typed>(id));
    if let Some(value) = offers::values(ui, id, r.has_focus() || held, rel, key, if buf == current { "" } else { &buf }) {
        if from != current && value != current {
            keep(ui, &from, value, Some(current.to_string()));
            return None;
        }
        forget(ui);
        return (value != current && valid(&value)).then_some(value);
    }
    if held && r.lost_focus() {
        keep(ui, &from, buf, seen);
        return None;
    }
    let escaped = (r.has_focus() || r.lost_focus()) && ui.input(|i| i.key_pressed(Key::Escape));
    if r.lost_focus() || escaped {
        forget(ui);
        if escaped {
            r.surrender_focus();
            return None;
        }
        let buf = buf.trim().to_string();
        if buf == current || buf == from.trim() || !valid(&buf) {
            return None;
        }
        if from != current {
            keep(ui, &from, buf, Some(current.to_string()));
            return None;
        }
        return Some(buf);
    }
    if r.has_focus() || r.changed() {
        keep(ui, &from, buf, seen);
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
                    ui.label(RichText::new(item).color(theme::palette().tag));
                    crate::clickable::clickable(ui, egui::Label::new(RichText::new("✕").color(theme::palette().muted))).on_hover_text("Remove").clicked()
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
    let held = offers::held(ui, id);
    if let Some(value) = offers::values(ui, id, r.has_focus() || held, rel, key, &buf) {
        let mut next = items.clone();
        if !next.contains(&value) {
            next.push(value);
        }
        ui.ctx().data_mut(|d| d.remove_temp::<String>(id));
        r.request_focus();
        return set(key, Value::List(next));
    }
    // a comma ends an item as Enter does
    let ended = buf.contains(',') || enter || (r.lost_focus() && !held);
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
