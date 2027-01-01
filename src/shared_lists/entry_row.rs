//! The row of an entry and the lines below it (EXT-570, EXT-599, EXT-601).

use super::fields;
use super::rows::{amount_text, state_of, Extra, RowId};
use super::state::ListsState;
use super::text;
use super::view::{line, row_frame, Click, Env};
use super::waiting_view::Do;
use crate::i18n::tr;
use crate::icon_pack;
use crate::list_model::*;
use eframe::egui::{self, pos2, vec2, Rect, Sense, TextStyle, Ui};

const SIGN: f32 = 16.0;

/// The amount as shown: what the person wants while a change waits.
fn shown_amount(entry: &Entry) -> String {
    let had = entry.amount.as_ref();
    match amount_text(entry) {
        Some(raw) if had.is_some_and(|a| a.raw == raw) => had.map(text::amount).unwrap_or_default(),
        Some(raw) => text::clean(&raw),
        None => String::new(),
    }
}

/// What stands at the right. The word of a waiting change stays; who added it gives way first, which
/// the details say too.
fn tail(entry: &Entry, amount: &str, who: &str, fits: impl Fn(&str) -> bool) -> String {
    let pending = entry.pending.as_ref().map(|p| text::status(&p.status)).unwrap_or_default();
    let unknown = if state_of(entry) == State::Unknown { text::state(State::Unknown) } else { String::new() };
    let joined = |parts: &[&str]| parts.iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ");
    let all = joined(&[&pending, &unknown, amount, who]);
    if fits(&all) {
        all
    } else {
        joined(&[&pending, &unknown, amount])
    }
}

/// The sign of the state, which ticks off or puts back when clicked.
fn sign(ui: &mut Ui, env: &Env, rect: Rect, entry: &Entry, writable: bool, clicks: &mut Vec<Click>) -> Option<Rect> {
    let colour = crate::theme::palette().text;
    let area = Rect::from_min_size(pos2(rect.left() + 2.0, rect.top()), vec2(SIGN + 4.0, rect.height()));
    line(ui, rect, rect.left() + 4.0, SIGN, text::sign(state_of(entry)), colour);
    if !writable {
        return None;
    }
    let resp = ui.interact(area, ui.scope_id().with(("shared-lists-sign", env.form, &entry.id)), Sense::click());
    let words = if state_of(entry) == State::Done { tr("shared-lists-put-back") } else { tr("shared-lists-tick") };
    let label = format!("{words}: {}", text::name(&entry.name));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone()));
    if crate::clickable::button_like(ui, resp).clicked() {
        clicks.push(Click::Tick(entry.id.clone()));
    }
    Some(area)
}

/// State sign, picture, name; at the right what waits, the amount and who added it, or the box for the
/// amount.
pub(super) fn entry_row(ui: &mut Ui, st: &mut ListsState, env: &Env, entry: &Entry, (chosen, focused): (bool, bool), clicks: &mut Vec<Click>) -> Rect {
    let (rect, resp) = row_frame(ui, env, chosen, focused);
    let palette = crate::theme::palette();
    let done = state_of(entry) == State::Done;
    let colour = if done { palette.muted } else { palette.text };
    let place = st.place(env.form);
    let writable = super::edit::writable(place);
    let typing = place.edit.amount.as_ref().is_some_and(|b| b.entry == entry.id);
    if let Some(area) = sign(ui, env, rect, entry, writable, clicks) {
        st.note(|| format!("sign:{}", entry.id), area);
    }
    let mut x = rect.left() + 4.0 + SIGN + 4.0;
    let side = env.row_h - 8.0;
    let picture = Rect::from_min_size(pos2(x, rect.center().y - side / 2.0), vec2(side, side));
    let tint = if chosen { palette.text } else { palette.muted };
    icon_pack::paint(env.pack.as_deref(), entry.picture.as_deref(), ui.painter(), picture, tint);
    x += side + 6.0;
    let amount = shown_amount(entry);
    let who = entry.added_by.as_deref().map(text::clean).unwrap_or_default();
    let name = text::name(&entry.name);
    let room = rect.right() - x - 4.0;
    if typing {
        let wide = room * 0.5;
        line(ui, rect, x, room - wide - 8.0, &name, colour);
        fields::amount_box(ui, st, env, Rect::from_min_max(pos2(rect.right() - 4.0 - wide, rect.top()), pos2(rect.right() - 4.0, rect.bottom())));
    } else {
        let font = TextStyle::Body.resolve(ui.style());
        let width = |words: &str, most: f32| crate::tree_kit::elided(ui.painter(), words, font.clone(), palette.muted, most).map_or(0.0, |g| g.size().x);
        let tail = tail(entry, &amount, &who, |all| width(&name, room) + width(all, room) + 8.0 <= room);
        let tail_w = width(&tail, room * 0.6);
        line(ui, rect, rect.right() - 4.0 - tail_w, room * 0.6, &tail, palette.muted);
        line(ui, rect, x, room - tail_w - 8.0, &name, colour);
    }
    let pending = entry.pending.as_ref().map(|p| text::status(&p.status)).unwrap_or_default();
    let label = [name, amount, text::state(state_of(entry)), who, pending].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, label.clone()));
    if resp.clicked() || resp.double_clicked() {
        clicks.push(Click::Row(RowId::Entry(entry.id.clone()), resp.double_clicked()));
    }
    rect
}

/// A line below an entry; an answer is given by a click or Enter.
pub(super) fn extra_row(ui: &mut Ui, env: &Env, extra: &Extra, (chosen, focused): (bool, bool), clicks: &mut Vec<Click>) -> Rect {
    let (rect, resp) = row_frame(ui, env, chosen, focused);
    let palette = crate::theme::palette();
    let x = rect.left() + 4.0 + SIGN + 4.0;
    let room = rect.right() - x - 4.0;
    let said = match extra {
        Extra::Words(words) => {
            line(ui, rect, x, room, words, palette.text_strong);
            words.clone()
        }
        Extra::Sides(theirs, yours) => {
            line(ui, rect, x, room / 2.0 - 4.0, theirs, palette.text);
            line(ui, rect, x + room / 2.0 + 4.0, room / 2.0 - 4.0, yours, palette.text);
            format!("{theirs}, {yours}")
        }
        Extra::Choice(words, _) => {
            line(ui, rect, x, room, &format!("→ {words}"), palette.accent);
            words.clone()
        }
    };
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, said.clone()));
    if resp.clicked() {
        if let Extra::Choice(_, ask) = extra {
            clicks.push(Click::Do(Do::Ask(ask.clone())));
        }
    }
    rect
}
