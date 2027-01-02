//! Keys of one frame act in the order typed. A view reads its single-key shortcuts one press at a time, and once one
//! of them opens a text field, everything typed after it in that frame is the field's: fast typing or a short stall
//! of the window then loses nothing and sets off no shortcut. It knows no view: the caller says which chords count. The lists move to the shared module of #1843 when it is there.

use crate::keys::Chord;
use eframe::egui::{Context, Event, FocusDirection, Id, InputState, Key, Modifiers};

fn modifiers(c: Chord) -> Modifiers {
    let mut m = Modifiers::NONE;
    if c.ctrl {
        m |= Modifiers::COMMAND;
    }
    if c.alt {
        m |= Modifiers::ALT;
    }
    if c.shift {
        m |= Modifiers::SHIFT;
    }
    m
}

/// Whether the event at `at` is a press of `c`: the key with exactly these modifiers. A bare `/` counts however
/// the keyboard types it (Shift+7 on a German one).
fn press_at(events: &[Event], at: usize, c: Chord) -> bool {
    let slash = c.key == Key::Slash && !c.ctrl && !c.alt && !c.shift;
    let typed_slash = |e: Option<&Event>| slash && matches!(e, Some(Event::Text(t)) if t == "/");
    match events.get(at) {
        Some(Event::Key { key, pressed: true, modifiers: held, .. }) => *key == c.key && (held.matches_exact(modifiers(c)) || typed_slash(events.get(at + 1))),
        other => typed_slash(other),
    }
}

/// The first press in `events` of one of `chords`, with its place; of two chords for one press the one named first.
pub fn first_press<T: Copy>(events: &[Event], chords: &[(T, Chord)]) -> Option<(usize, T, Chord)> {
    (0..events.len()).find_map(|at| chords.iter().find(|(_, c)| press_at(events, at, *c)).map(|(what, c)| (at, *what, *c)))
}

/// Removes the press at `at`, and for a key without Ctrl the character it typed before the next press.
pub fn take_press(events: &mut Vec<Event>, at: usize, c: Chord) {
    if !matches!(events.remove(at), Event::Key { .. }) || c.ctrl {
        return;
    }
    // (the space key types a space, not its name)
    let typed = if c.key == Key::Space { " " } else { c.key.symbol_or_name() };
    let next = events[at..].iter().position(|e| matches!(e, Event::Text(_) | Event::Key { pressed: true, .. }));
    if let Some(i) = next.map(|i| at + i) {
        if matches!(&events[i], Event::Text(t) if t.eq_ignore_ascii_case(typed)) {
            events.remove(i);
        }
    }
}

/// Presses taken out of a frame until their view is drawn, so that no other part of the window reads them first.
#[derive(Debug, Default)]
pub struct Held {
    /// the whole input of the frame, as it was typed
    before: Vec<Event>,
    taken: Vec<Event>,
}

impl Held {
    /// Calls `take`, which takes one press out of the input, until it takes none, and keeps what it took.
    pub fn take(input: &mut InputState, mut take: impl FnMut(&mut InputState) -> bool) -> Held {
        let before = input.events.clone();
        while take(input) {}
        let mut left = input.events.iter().peekable();
        let taken = before.iter().filter(|e| left.next_if(|l| l == e).is_none()).cloned().collect();
        Held { before, taken }
    }

    /// Puts the presses back into their places among what the window left.
    pub fn give_back(self, input: &mut InputState) {
        if self.taken.is_empty() {
            return;
        }
        let mut left = std::mem::take(&mut input.events).into_iter().peekable();
        let mut taken = self.taken.into_iter().peekable();
        for event in self.before {
            if let Some(e) = left.next_if(|l| *l == event).or_else(|| taken.next_if(|t| *t == event)) {
                input.events.push(e);
            }
        }
        input.events.extend(left);
        input.events.extend(taken);
    }
}

/// An event of the keyboard: a key or what it typed.
fn is_keyboard(event: &Event) -> bool {
    matches!(event, Event::Key { .. } | Event::Text(_) | Event::Paste(_) | Event::Cut | Event::Copy | Event::Ime(_))
}

/// Gives the text field `id` egui's focus at once, before it is drawn, so that it reads the rest of this frame's input.
pub fn focus(ctx: &Context, id: Id) {
    ctx.memory_mut(|m| {
        m.request_focus(id);
        m.move_focus(FocusDirection::None);
    });
}

/// The press at `at` opened the text field `id`: the keys before it are gone, what follows is the field's.
pub fn hand_over(ctx: &Context, id: Id, at: usize) {
    ctx.input_mut(|i| {
        let mut seen = 0;
        i.events.retain(|e| {
            seen += 1;
            seen > at || !is_keyboard(e)
        });
    });
    focus(ctx, id);
}

/// Whether something before `at` changes the text of a field, or moves in it. A press that saves or leaves the field
/// then has to wait until the field has taken it in, or half of what was typed is saved.
pub fn typed_before(events: &[Event], at: usize) -> bool {
    events.iter().take(at).any(|e| matches!(e, Event::Text(_) | Event::Paste(_) | Event::Cut | Event::Ime(_) | Event::Key { pressed: true, .. }))
}

/// Takes the keyboard events from `at` on out of the input, for the next frame.
pub fn split_later(input: &mut InputState, at: usize) -> Vec<Event> {
    let (later, other): (Vec<Event>, Vec<Event>) = input.events.split_off(at).into_iter().partition(is_keyboard);
    input.events.extend(other);
    later
}

/// Puts the events kept from the last frame before those of this one.
pub fn put_first(input: &mut InputState, later: Vec<Event>) {
    input.events.splice(0..0, later);
}

#[cfg(test)]
#[path = "typed_ahead_tests.rs"]
mod tests;
