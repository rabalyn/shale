//! The text fields and the buttons of changing: the line for adding above the entries (EXT-603), the
//! amount box in a row and what the head says about changes (EXT-599, EXT-602).

use super::adding;
use super::edit::writable;
use super::keys::Act;
use super::state::{Form, ListsState, Place};
use super::text;
use super::view::{button, small, Click, Env};
use crate::i18n::{tr, tr_args, tr_count};
use crate::list_model::{NoWrite, State};
use eframe::egui::{self, Rect, RichText, Ui};

/// The ids of the text fields of a view; a key typed in one of them is the field's.
pub fn field_ids(form: Form) -> [egui::Id; 3] {
    [egui::Id::unique(("shared-lists-filter", form)), add_id(form), amount_id(form)]
}

/// A text field of a view, in the order of [`field_ids`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    Filter,
    Add,
    Amount,
}

/// The field that was given the keyboard and has not been drawn since; only one that will be drawn counts.
pub(super) fn pending(place: &Place) -> Option<Field> {
    let lines = writable(place) && !place.edit.waiting;
    if place.focus_filter {
        Some(Field::Filter)
    } else if place.edit.focus_add && lines && place.content().is_some() {
        Some(Field::Add)
    } else {
        (place.edit.focus_amount && lines && place.edit.amount.is_some()).then_some(Field::Amount)
    }
}

/// The field that had the keyboard at the end of the last frame.
pub(super) fn focused(place: &Place) -> Option<Field> {
    if place.filter_focused {
        Some(Field::Filter)
    } else if place.edit.add_focused {
        Some(Field::Add)
    } else {
        place.edit.amount_focused.then_some(Field::Amount)
    }
}

/// The id of `field` in the view of `form`.
pub(super) fn id_of(form: Form, field: Field) -> egui::Id {
    field_ids(form)[field as usize]
}

fn add_id(form: Form) -> egui::Id {
    egui::Id::unique(("shared-lists-add", form))
}

fn amount_id(form: Form) -> egui::Id {
    egui::Id::unique(("shared-lists-amount-box", form))
}

fn warning(ui: &mut Ui, words: String) {
    ui.add(egui::Label::new(RichText::new(words).color(crate::theme::palette().link_missing)).wrap());
}

/// The line for adding, how it is understood, and why the last one was not taken.
pub(super) fn add_line(ui: &mut Ui, st: &mut ListsState, env: &Env) {
    if !writable(st.place(env.form)) || st.place(env.form).content().is_none() {
        st.place_mut(env.form).edit.add_focused = false;
        return;
    }
    let hint = env.keys.labelled(&tr("shared-lists-add-hint"), Act::AddLine);
    let place = st.place_mut(env.form);
    let resp = ui.add(egui::TextEdit::singleline(&mut place.edit.add).id(add_id(env.form)).hint_text(hint).desired_width(f32::INFINITY));
    if std::mem::take(&mut place.edit.focus_add) {
        resp.request_focus();
    }
    place.edit.add_focused = env.active && resp.has_focus();
    if resp.changed() {
        place.edit.add_failed = None;
    }
    let said = adding::understand(&place.edit.add);
    let failed = place.edit.add_failed.clone();
    st.note(|| "add".to_string(), resp.rect);
    if let Some(said) = said {
        let words = match &said.amount {
            Some(amount) => format!("{}, {}", text::clean(&said.name), text::clean(amount)),
            None => text::clean(&said.name),
        };
        ui.add(egui::Label::new(small(tr_args("shared-lists-add-understood", &[("entry", &words)]))).wrap());
    }
    if let Some(why) = failed {
        warning(ui, text::refusal(&why));
    }
}

/// The box for the amount, in the part `rect` of its row.
pub(super) fn amount_box(ui: &mut Ui, st: &mut ListsState, env: &Env, rect: Rect) {
    let place = st.place_mut(env.form);
    let Some(open) = place.edit.amount.as_mut() else { return };
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    let field = egui::TextEdit::singleline(&mut open.text).id(amount_id(env.form)).hint_text(tr("shared-lists-amount-hint")).desired_width(rect.width());
    let resp = child.add(field);
    if std::mem::take(&mut place.edit.focus_amount) {
        resp.request_focus();
    }
    place.edit.amount_focused = env.active && resp.has_focus();
    st.note(|| "amount".to_string(), rect);
}

/// The buttons of changing, each with its key.
pub(super) fn buttons(ui: &mut Ui, st: &mut ListsState, env: &Env, clicks: &mut Vec<Click>) {
    let place = st.place(env.form);
    let Some(account) = place.held.clone() else { return };
    let entry = place.entry().map(super::rows::state_of);
    if writable(place) {
        if let Some(state) = entry {
            let words = if state == State::Done { tr("shared-lists-put-back") } else { tr("shared-lists-tick") };
            button(ui, st, env, words, Act::Tick, clicks);
            button(ui, st, env, tr("shared-lists-change-amount"), Act::SetAmount, clicks);
        }
        button(ui, st, env, tr("shared-lists-add"), Act::AddLine, clicks);
        if account.waiting.can_undo {
            button(ui, st, env, tr("shared-lists-undo"), Act::Undo, clicks);
        }
    }
    button(ui, st, env, tr("shared-lists-waiting-title"), Act::Waiting, clicks);
}

/// How many changes wait, why nothing can be changed, and what was not done.
pub(super) fn head_notes(ui: &mut Ui, st: &mut ListsState, env: &Env) {
    let place = st.place(env.form);
    let Some(account) = place.held.clone() else { return };
    let failed = place.edit.failed.clone();
    let waiting = &account.waiting;
    if !waiting.changes.is_empty() {
        let resp = ui.add(egui::Label::new(tr_count("shared-lists-waiting-count", waiting.changes.len())).wrap());
        st.note(|| "waiting-count".to_string(), resp.rect);
    }
    if !waiting.unreadable.is_empty() || !waiting.notices.is_empty() {
        warning(ui, tr("shared-lists-something-to-read"));
    }
    if let Some(why) = waiting.no_write {
        let words = match why {
            NoWrite::NotOffered => tr("shared-lists-read-only-not-offered"),
            NoWrite::TooOld => tr("shared-lists-read-only-too-old"),
        };
        ui.add(egui::Label::new(words).wrap());
    }
    if waiting.other_sends {
        ui.add(egui::Label::new(tr("shared-lists-other-sends")).wrap());
    }
    if let Some(why) = failed {
        warning(ui, text::refusal(&why));
    }
}
