//! Keys act in the order pressed (KEY-091, KEY-092). Several presses can arrive in one frame, and a field that a key
//! opens may get the keyboard only a frame or more later. A reader of shortcuts takes its presses one at a time
//! ([`in_order`]); once something opened ([`opened`]), what follows waits in the context and is given back when the
//! focus has moved ([`bring_back`]), or is dropped: it never acts on anything else. It knows no view.

use crate::keys::is_modifier_key;
use eframe::egui::{Context, Event, FocusDirection, Id, InputState, Key, Modifiers};

/// How many events can wait, far more than is typed while something is waited for; what is over it is dropped, never
/// acted on.
const LIMIT: usize = 4096;
/// How many frames what was typed waits for the focus to move before it is dropped.
const WAIT_FRAMES: u8 = 5;

/// What the code that read one press says.
pub enum After {
    GoOn,
    Opened,
}

/// An event of the keyboard: a key or what it typed.
pub(crate) fn is_keyboard(event: &Event) -> bool {
    matches!(event, Event::Key { .. } | Event::Text(_) | Event::Paste(_) | Event::Cut | Event::Copy | Event::Ime(_))
}

/// A press of something: a key that is no modifier alone, or what arrives without one. Releases and modifiers are none.
fn is_press(event: &Event) -> bool {
    match event {
        Event::Key { key, pressed, .. } => *pressed && !is_modifier_key(*key),
        other => is_keyboard(other),
    }
}

/// The keyboard events that wait, in the order typed.
#[derive(Clone, Debug, Default)]
pub struct TypedAhead {
    events: Vec<Event>,
}

impl TypedAhead {
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    fn push(&mut self, event: Event) {
        if self.events.len() < LIMIT {
            self.events.push(event);
        }
    }

    /// Puts what was typed after it at the end; what is over the limit is dropped.
    pub fn append(&mut self, later: TypedAhead) {
        for event in later.events {
            self.push(event);
        }
    }

    /// Takes what a person typed out of the frame's input: text, paste, cut, composed text, and the presses without
    /// Ctrl, Alt or Cmd. Chords with them stay for the window, as do modifier keys alone and releases.
    pub fn take_typed(&mut self, input: &mut InputState) {
        input.events.retain(|e| {
            let chord = matches!(e, Event::Key { modifiers: m, .. } if m.ctrl || m.alt || m.command || m.mac_cmd);
            let typed = is_press(e) && !chord && !matches!(e, Event::Copy);
            if typed {
                self.push(e.clone());
            }
            !typed
        });
    }

    /// Takes every press from the event at `at` on out of the frame's input, chords included.
    pub fn take_from(&mut self, input: &mut InputState, at: usize) {
        let mut seen = 0;
        input.events.retain(|e| {
            let taken = seen >= at && is_press(e);
            seen += 1;
            if taken {
                self.push(e.clone());
            }
            !taken
        });
    }

    /// What waits from the first Enter, Esc or Tab that follows something on: a field has to take in the text
    /// before such a press is read, or it is saved or closed with half of it.
    fn split_leaving(&mut self) -> TypedAhead {
        let leaves = |e: &Event| matches!(e, Event::Key { key: Key::Enter | Key::Escape | Key::Tab, pressed: true, .. });
        let at = self.events.iter().enumerate().skip(1).find(|(_, e)| leaves(e)).map_or(self.events.len(), |(at, _)| at);
        TypedAhead { events: self.events.split_off(at) }
    }

    /// Puts what waits in front of the frame's own events.
    fn give_back(&mut self, input: &mut InputState) {
        input.events.splice(0..0, self.events.drain(..));
    }
}

#[derive(Clone, Default)]
struct Store {
    kept: TypedAhead,
    /// Something opened: what is kept waits for the focus to move. Without it, it waits for the next frame.
    until_focus: Option<Waiting>,
}

#[derive(Clone, Copy)]
struct Waiting {
    /// What had the focus when it opened.
    from: Option<Id>,
    /// The frames that began without a move.
    frames: u8,
    /// A modal window was up meanwhile.
    modal: bool,
    /// The other widget that had the focus at the end of a frame (see [`end_frame`]).
    field: Option<Id>,
}

fn store_id() -> Id {
    Id::unique("typed-ahead")
}

fn with_store<R>(ctx: &Context, f: impl FnOnce(&mut Store) -> R) -> R {
    ctx.data_mut(|d| f(d.get_temp_mut_or_default::<Store>(store_id())))
}

/// Is something kept, or is something that opened waited for.
pub fn is_waiting(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<Store>(store_id())).is_some_and(|s| !s.kept.is_empty() || s.until_focus.is_some())
}

fn wait_from(ctx: &Context, from: Option<Id>) {
    // a Tab or an arrow of this frame must not take the focus away from the field that opens
    ctx.memory_mut(|m| m.move_focus(FocusDirection::None));
    with_store(ctx, |s| s.until_focus = Some(Waiting { from, frames: 0, modal: false, field: None }));
    ctx.request_repaint();
}

/// Something opened that will take the keyboard: what is kept, and what is typed meanwhile, waits until the focus
/// has moved. To be called before the new field takes the focus.
pub fn opened(ctx: &Context) {
    let from = ctx.memory(|m| m.focused());
    wait_from(ctx, from);
}

/// What [`opened`] waits for has the keyboard already, without egui's focus: the wait ends, and what is kept comes
/// back in the next frame.
pub fn taken(ctx: &Context) {
    if !is_waiting(ctx) {
        return;
    }
    with_store(ctx, |s| s.until_focus = None);
    ctx.request_repaint();
}

/// Nothing opened after all: what is kept is dropped and the wait ends.
pub fn forget(ctx: &Context) {
    with_store(ctx, |s| *s = Store::default());
}

/// Keeps `rest`, taken out of this frame, for the next one (or for what [`opened`] waits for). It goes in front of
/// what waits already: that was typed later.
pub fn keep(ctx: &Context, mut rest: TypedAhead) {
    if rest.is_empty() {
        return;
    }
    with_store(ctx, |s| {
        rest.append(std::mem::take(&mut s.kept));
        s.kept = rest;
    });
    ctx.request_repaint();
}

/// The last thing of a frame: notes the field that has taken the focus. egui takes the focus away at the start of a
/// frame with a bare Esc, so [`bring_back`] cannot ask for it then.
pub fn end_frame(ctx: &Context) {
    if !is_waiting(ctx) {
        return;
    }
    let focused = ctx.memory(|m| m.focused());
    with_store(ctx, |s| {
        if let Some(wait) = &mut s.until_focus {
            if focused.is_some() && focused != wait.from {
                wait.field = focused;
            }
        }
    });
}

/// Once per frame, before anything reads the input: gives back what was kept, in front of the frame's own events.
/// While the focus has not moved after [`opened`], the presses of the frame are kept too.
pub fn bring_back(ctx: &Context) {
    if !is_waiting(ctx) {
        return;
    }
    let mut store = with_store(ctx, std::mem::take);
    // the window lost the keyboard: what was typed for a field that opens is dropped; what only waits for the next
    // frame was typed before and is given back
    if store.until_focus.is_some() && ctx.input(|i| i.events.contains(&Event::WindowFocused(false))) {
        return;
    }
    // the field that had the focus and lost it to an Esc of this frame: it gets back what was typed before that
    let mut arrived = None;
    if let Some(wait) = &mut store.until_focus {
        let (focused, modal) = ctx.memory(|m| (m.focused(), m.top_modal_layer().is_some()));
        // the window that opened is closed again
        if wait.modal && !modal {
            return;
        }
        let esc = ctx.input(|i| i.events.iter().any(|e| matches!(e, Event::Key { key: Key::Escape, pressed: true, modifiers, .. } if modifiers.is_none())));
        // without an Esc a field that is gone again is not one to type for: what follows would act on what is behind it
        arrived = focused.filter(|f| Some(*f) != wait.from).or(wait.field.filter(|_| focused.is_none() && esc));
        if arrived.is_none() {
            wait.frames += 1;
            wait.modal |= modal;
            // a Tab or an arrow of this frame moves to some other widget, which is not what is waited for
            ctx.memory_mut(|m| m.move_focus(FocusDirection::None));
            let over = wait.frames >= WAIT_FRAMES;
            ctx.input_mut(|i| store.kept.take_from(i, 0));
            if !over {
                with_store(ctx, |s| *s = store);
                ctx.request_repaint();
            }
            return;
        }
        store.until_focus = None;
    }
    ctx.input_mut(|i| {
        store.kept.take_from(i, 0);
        let later = store.kept.split_leaving();
        store.kept.give_back(i);
        store.kept = later;
    });
    if !store.kept.is_empty() {
        // the Esc that took the focus is held for the next frame: the letters before it still go into the field
        if let Some(field) = arrived {
            ctx.memory_mut(|m| {
                if m.focused().is_none() {
                    m.request_focus(field);
                }
            });
        }
        with_store(ctx, |s| *s = store);
        ctx.request_repaint();
    }
}

/// Is `event` a repeat of the held key that `first` pressed.
fn is_repeat_of(event: &Event, first: &Event) -> bool {
    let Event::Key { key, modifiers, pressed: true, repeat: true, .. } = event else { return false };
    matches!(first, Event::Key { key: k, modifiers: m, .. } if k == key && m == modifiers)
}

/// The places of each press with the text that belongs to it, in order.
fn slices(events: &[Event]) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    // the last press is a key whose text may still follow
    let mut open = false;
    for (at, event) in events.iter().enumerate() {
        match out.last_mut() {
            Some(slice) if open && matches!(event, Event::Text(_)) => {
                slice.push(at);
                open = false;
            }
            // a held key repeating is one press with its first
            Some(slice) if is_repeat_of(event, &events[slice[0]]) => {
                slice.push(at);
                open = true;
            }
            _ if is_press(event) => {
                out.push(vec![at]);
                open = matches!(event, Event::Key { .. });
            }
            _ => {}
        }
    }
    out
}

/// What was held when `press` was typed; only a key says it.
fn held_at(press: Option<&Event>) -> Option<Modifiers> {
    match press {
        Some(Event::Key { modifiers, .. }) => Some(*modifiers),
        _ => None,
    }
}

/// Runs `act` with `held` as the modifiers of the input. `input.modifiers` says what is held at the end of the
/// frame: "Ctrl down, O, Ctrl up" would read as a bare O.
fn read_with(ctx: &Context, held: Option<Modifiers>, act: &mut impl FnMut() -> After) -> After {
    let Some(held) = held else { return act() };
    let frame = ctx.input_mut(|i| std::mem::replace(&mut i.modifiers, held));
    let after = act();
    ctx.input_mut(|i| i.modifiers = frame);
    after
}

/// Shows `act` the frame's input one press at a time, in the order pressed (the other presses are not in the input
/// while it runs, and `input.modifiers` is what was held at that press). What `act` does not consume stays at its old place. After [`After::Opened`] every press that
/// follows is kept (see [`bring_back`]).
pub fn in_order(ctx: &Context, mut act: impl FnMut() -> After) {
    let slices = ctx.input(|i| slices(&i.events));
    if slices.len() <= 1 {
        let from = ctx.memory(|m| m.focused());
        let held = ctx.input(|i| held_at(slices.first().map(|s| &i.events[s[0]])));
        if matches!(read_with(ctx, held, &mut act), After::Opened) {
            wait_from(ctx, from);
        }
        return;
    }
    let mut left: Vec<Option<Event>> = ctx.input_mut(|i| std::mem::take(&mut i.events)).into_iter().map(Some).collect();
    for (n, slice) in slices.iter().enumerate() {
        let first = slice[0];
        let shown: Vec<usize> = (0..left.len()).filter(|at| slice.contains(at) || left[*at].as_ref().is_some_and(|e| !is_keyboard(e) || (!is_press(e) && *at < first))).collect();
        let given: Vec<Event> = shown.iter().filter_map(|at| left[*at].clone()).collect();
        ctx.input_mut(|i| i.events = given);
        let from = ctx.memory(|m| m.focused());
        let after = read_with(ctx, held_at(left[first].as_ref()), &mut act);
        let mut back = ctx.input_mut(|i| std::mem::take(&mut i.events)).into_iter().peekable();
        for at in shown {
            if back.next_if(|e| Some(e) == left[at].as_ref()).is_none() {
                left[at] = None;
            }
        }
        if matches!(after, After::Opened) {
            let mut rest = TypedAhead::default();
            for at in slices[n + 1..].iter().flatten() {
                if let Some(event) = left[*at].take() {
                    rest.push(event);
                }
            }
            wait_from(ctx, from);
            keep(ctx, rest);
            break;
        }
    }
    ctx.input_mut(|i| i.events = left.into_iter().flatten().collect());
}

#[cfg(test)]
#[path = "typed_ahead_tests.rs"]
mod tests;
