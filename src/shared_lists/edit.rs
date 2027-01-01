//! What the person changes from a view (EXT-602): each request goes to the source, and only what the
//! source then gives is shown. What was typed stays when a request is not done.

use super::adding;
use super::fields::{self, Field};
use super::keys::{Act, ListKeys};
use super::rows::*;
use super::state::{Form, ListsState, Pane, Place};
use super::typed_ahead;
use crate::list_model::*;
use eframe::egui::{Event, Key as Press, Modifiers, Ui};

/// The amount being typed in the row of an entry.
#[derive(Debug)]
pub struct AmountBox {
    pub entry: String,
    /// what the row showed when the box was opened
    pub seen: ShownValue,
    pub text: String,
    pub failed: Option<AskFail>,
}

/// What a place keeps of changing.
#[derive(Debug, Default)]
pub struct Edit {
    pub amount: Option<AmountBox>,
    pub focus_amount: bool,
    /// the amount box had the keyboard at the end of the last frame
    pub amount_focused: bool,
    /// the line for adding
    pub add: String,
    pub focus_add: bool,
    pub add_focused: bool,
    pub add_failed: Option<AskFail>,
    /// a request from the list or the waiting changes that was not done
    pub failed: Option<AskFail>,
    /// "Waiting changes" is open
    pub waiting: bool,
    /// the answer of "Waiting changes" the keyboard is on
    pub pick: usize,
    pub pick_moved: bool,
    /// moves when the rows must be made again
    pub no: u64,
    /// keys of the last frame that wait until a field took the text typed before them
    pub later: Vec<Event>,
}

/// Can the shown account be changed.
pub fn writable(place: &Place) -> bool {
    place.held.as_ref().is_some_and(|a| a.waiting.no_write.is_none())
}

/// The next entry below the keyboard that is still open, else the first above it.
fn next_open(place: &Place) -> Option<String> {
    let content = place.content()?;
    let open = |row: &Row| match row {
        Row::Entry { at, id, .. } => content.entries.get(*at).filter(|e| state_of(e) != State::Done).map(|_| id.clone()),
        _ => None,
    };
    let here = place.cursor.at.min(place.rows.len());
    place.rows.iter().skip(here + 1).find_map(open).or_else(|| place.rows.iter().take(here).find_map(open))
}

/// What the keys did to a field that had the keyboard.
pub(super) enum Typed {
    /// it keeps the keyboard, and what is left of the input is its own
    Keeps,
    /// it gave the keyboard back; an act may be left to do
    Left(Option<Act>),
}

/// A press that saves what is in a field, or leaves the field.
enum Leave {
    Enter,
    Escape,
    Act(Act),
}

/// The first such press of this frame for `field`, with its place in the input.
fn leaving(events: &[Event], field: Field, keys: &ListKeys) -> Option<(usize, Leave)> {
    let filter = field == Field::Filter;
    let acts: &[Act] = if filter { &[Act::Back, Act::NextPane, Act::PrevPane, Act::Open] } else { &[Act::NextPane, Act::PrevPane] };
    let act = keys.next_press(events, |a| acts.contains(&a)).map(|(at, act, _)| (at, Leave::Act(act)));
    if filter {
        return act;
    }
    let fixed = events.iter().enumerate().find_map(|(at, e)| match e {
        Event::Key { key: Press::Enter, pressed: true, modifiers, .. } if modifiers.matches_logically(Modifiers::NONE) => Some((at, Leave::Enter)),
        Event::Key { key: Press::Escape, pressed: true, modifiers, .. } if modifiers.matches_logically(Modifiers::NONE) => Some((at, Leave::Escape)),
        _ => None,
    });
    act.into_iter().chain(fixed).min_by_key(|(at, _)| *at)
}

impl ListsState {
    /// Gives `ask` to the source; when it is done, what the source holds now is shown at once.
    pub fn send(&mut self, form: Form, ask: Ask, source: &mut dyn Source) -> Result<(), AskFail> {
        let Some(key) = self.place(form).list.as_ref().map(|l| l.key.clone()) else { return Err(AskFail::Gone) };
        source.change(&key, ask)?;
        let place = self.place_mut(form);
        place.edit.failed = None;
        place.edit.no += 1;
        self.update(&*source);
        self.moved(form);
        Ok(())
    }

    /// `send` for a request with no field of its own: the reason of a failure is said in the head.
    pub fn send_or_say(&mut self, form: Form, ask: Ask, source: &mut dyn Source) -> bool {
        let done = self.send(form, ask, source);
        let ok = done.is_ok();
        if let Err(why) = done {
            self.place_mut(form).edit.failed = Some(why);
        }
        ok
    }

    /// Ticks the entry off or puts it back; after ticking off the keyboard goes to the next open one.
    pub(super) fn tick(&mut self, form: Form, source: &mut dyn Source) {
        let place = self.place(form);
        if place.pane == Pane::Tree {
            return;
        }
        let Some(entry) = place.entry() else { return };
        let (id, seen) = (entry.id.clone(), entry.shown());
        self.tick_entry(form, id, seen, source);
    }

    /// The sign of a row was clicked. What the row showed is taken before the choice moves to it, which takes in what waited:
    /// a click acts on the entry as it was drawn (EXT-602).
    pub(super) fn tick_clicked(&mut self, form: Form, id: String, source: &mut dyn Source) {
        let shown = self.place(form).content().and_then(|c| c.entries.iter().find(|e| e.id == id)).map(Entry::shown);
        let Some(seen) = shown else { return };
        self.place_mut(form).pane = Pane::Entries;
        self.choose_row(form, RowId::Entry(id.clone()));
        self.tick_entry(form, id, seen, source);
    }

    fn tick_entry(&mut self, form: Form, entry: String, seen: ShownValue, source: &mut dyn Source) {
        let place = self.place(form);
        if !writable(place) {
            return;
        }
        let Some(list) = place.list.clone() else { return };
        let done = seen.state == State::Done;
        // the keyboard goes on only from the entry itself
        let here = place.entry().is_some_and(|e| e.id == entry);
        let next = if done || !here { None } else { next_open(place) };
        let list = list.list;
        let ask = if done { Ask::PutBack { list, entry, seen } } else { Ask::Done { list, entry, seen } };
        if self.send_or_say(form, ask, source) {
            if let Some(next) = next {
                self.choose_row(form, RowId::Entry(next));
            }
        }
    }

    /// Opens the box for the amount of the entry, with the text it has.
    pub(super) fn start_amount(&mut self, form: Form) {
        let place = self.place(form);
        if place.pane == Pane::Tree || !writable(place) {
            return;
        }
        let Some(entry) = place.entry() else { return };
        let (id, text, seen) = (entry.id.clone(), amount_text(entry).unwrap_or_default(), entry.shown());
        let place = self.place_mut(form);
        place.pane = Pane::Entries;
        if place.edit.amount.as_ref().is_none_or(|b| b.entry != id) {
            place.edit.amount = Some(AmountBox { entry: id, seen, text, failed: None });
        }
        place.edit.focus_amount = true;
        place.edit.no += 1;
        self.moved(form);
    }

    pub(super) fn close_amount(&mut self, form: Form) {
        let place = self.place_mut(form);
        place.edit.amount = None;
        place.edit.amount_focused = false;
        place.edit.no += 1;
        self.moved(form);
    }

    fn save_amount(&mut self, form: Form, source: &mut dyn Source) {
        let place = self.place(form);
        let (Some(open), Some(list)) = (place.edit.amount.as_ref(), place.list.as_ref()) else { return };
        let ask = Ask::Amount { list: list.list.clone(), entry: open.entry.clone(), amount: open.text.clone(), seen: open.seen.clone() };
        match self.send(form, ask, source) {
            Ok(()) => self.close_amount(form),
            Err(why) => {
                let place = self.place_mut(form);
                if let Some(open) = place.edit.amount.as_mut() {
                    open.failed = Some(why);
                }
                place.edit.focus_amount = true;
                place.edit.no += 1;
                self.moved(form);
            }
        }
    }

    pub(super) fn start_add(&mut self, form: Form) {
        let place = self.place_mut(form);
        if !writable(place) {
            return;
        }
        place.pane = Pane::Entries;
        place.edit.waiting = false;
        place.edit.focus_add = true;
        place.cursor.chosen = false;
    }

    /// Enter in the line for adding: empty afterwards, or as typed with the reason.
    pub(super) fn add(&mut self, form: Form, source: &mut dyn Source) {
        let place = self.place(form);
        let (Some(said), Some(list)) = (adding::understand(&place.edit.add), place.list.as_ref()) else { return };
        let ask = Ask::Add { list: list.list.clone(), name: said.name, amount: said.amount };
        let done = self.send(form, ask, source);
        let place = self.place_mut(form);
        place.edit.add_failed = done.as_ref().err().cloned();
        if done.is_ok() {
            place.edit.add.clear();
        }
    }

    pub(super) fn undo(&mut self, form: Form, source: &mut dyn Source) {
        if writable(self.place(form)) {
            self.send_or_say(form, Ask::Undo, source);
        }
    }

    /// The keys of this frame while `field` has the keyboard: Enter, Esc and the keys that leave it; everything
    /// else is the field's. A press that follows typed text waits for the next frame, when the field has the text,
    /// so that no half of it is sent.
    pub(super) fn field_keys(&mut self, ui: &Ui, form: Form, field: Field, keys: &ListKeys, source: &mut dyn Source) -> Typed {
        loop {
            let Some((at, leave)) = ui.input(|i| leaving(&i.events, field, keys)) else { return Typed::Keeps };
            if ui.input(|i| typed_ahead::typed_before(&i.events, at)) {
                self.defer(ui, form, field, at);
                return Typed::Keeps;
            }
            ui.input_mut(|i| drop(i.events.remove(at)));
            match leave {
                Leave::Enter if field == Field::Add => self.add(form, source),
                Leave::Enter => {
                    self.save_amount(form, source);
                    if self.place(form).edit.amount.is_none() {
                        super::view::release_focus(ui);
                        return Typed::Left(None);
                    }
                }
                Leave::Escape => return self.leave_field(ui, form, field, None),
                Leave::Act(act) => return self.leave_field(ui, form, field, Some(act)),
            }
        }
    }

    fn leave_field(&mut self, ui: &Ui, form: Form, field: Field, act: Option<Act>) -> Typed {
        super::view::release_focus(ui);
        match field {
            Field::Filter => {
                let place = self.place_mut(form);
                place.filter_focused = false;
                // Enter only leaves the box, and Esc goes on only to empty it
                let goes_on = match act {
                    Some(Act::Back) => !place.filter.is_empty(),
                    Some(Act::Open) => false,
                    _ => true,
                };
                return Typed::Left(act.filter(|_| goes_on));
            }
            Field::Add => self.place_mut(form).edit.add_focused = false,
            Field::Amount => self.close_amount(form),
        }
        Typed::Left(act)
    }

    /// Keeps the presses from `at` on for the next frame; the field reads what was typed before them.
    fn defer(&mut self, ui: &Ui, form: Form, field: Field, at: usize) {
        self.place_mut(form).edit.later = ui.input_mut(|i| typed_ahead::split_later(i, at));
        // Esc or Tab in the frame may have taken egui's focus away already
        typed_ahead::focus(ui.ctx(), fields::id_of(form, field));
        ui.ctx().request_repaint();
    }
}
