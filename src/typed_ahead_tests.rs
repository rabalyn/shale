use super::*;
use eframe::egui::{Modifiers, PointerButton, Pos2, RawInput, TextEdit, Ui};

fn key(k: Key, modifiers: Modifiers, pressed: bool) -> Event {
    Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers }
}

fn down(k: Key) -> Event {
    key(k, Modifiers::NONE, true)
}

fn text(t: &str) -> Event {
    Event::Text(t.to_string())
}

/// What the events are, in order (egui marks a key pressed twice as a repeat, so events are not compared as they are).
fn names(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .map(|e| match e {
            Event::Text(t) => format!("'{t}'"),
            Event::Paste(t) => format!("paste {t}"),
            Event::Key { key, pressed, .. } => format!("{}{}", if *pressed { "" } else { "up " }, key.name()),
            Event::Cut => "cut".into(),
            Event::Copy => "copy".into(),
            Event::PointerButton { .. } => "button".into(),
            _ => "other".into(),
        })
        .collect()
}

/// The names of the keyboard events of the frame's input.
fn keyboard(ctx: &Context) -> Vec<String> {
    ctx.input(|i| names(&i.events.iter().filter(|e| is_keyboard(e)).cloned().collect::<Vec<_>>()))
}

fn run(ctx: &Context, events: Vec<Event>, mut draw: impl FnMut(&mut Ui)) {
    let mut out = ctx.run_ui(RawInput { events, ..Default::default() }, |ui| draw(ui));
    out.textures_delta.clear();
}

/// Consumes the press of O and its text, and says it opened something.
fn open_on_o(ctx: &Context) -> After {
    let found = ctx.input_mut(|i| {
        let found = i.events.iter().any(|e| matches!(e, Event::Key { key: Key::O, pressed: true, .. }));
        if found {
            i.events.retain(|e| !matches!(e, Event::Key { key: Key::O, .. }) && *e != text("o"));
        }
        found
    });
    if found {
        After::Opened
    } else {
        After::GoOn
    }
}

fn field(ui: &mut Ui, value: &mut String, take_focus: bool) {
    let r = ui.add(TextEdit::singleline(value).id(Id::unique("field")));
    if take_focus {
        r.request_focus();
    }
}

// spec: KEY-091
// the break: in `take_typed` drop `!chord &&`: the Ctrl chord is taken out of the window's input
#[test]
fn key_091_typed_events_are_taken_in_order_chords_stay_and_the_limit_holds() {
    let ctx = Context::default();
    let chord = key(Key::S, Modifiers::COMMAND, true);
    ctx.input_mut(|i| {
        i.events = vec![down(Key::A), text("a"), chord.clone(), key(Key::A, Modifiers::NONE, false), Event::Paste("p".into()), Event::Copy, Event::Cut];
        let mut typed = TypedAhead::default();
        typed.take_typed(i);
        assert_eq!(names(&i.events), ["S", "up A", "copy"]);
        assert_eq!(names(&typed.events), ["A", "'a'", "paste p", "cut"]);
        i.events = (0..LIMIT + 40).map(|_| text("x")).collect();
        typed.take_typed(i);
        assert_eq!(typed.events.len(), LIMIT);
        assert!(i.events.is_empty(), "what is over the limit is dropped, not left to act");
    });
}

// spec: KEY-091
// the break: in `slices` drop the arm that gives a text to the press before it
#[test]
fn key_091_each_press_is_shown_with_its_text_also_space_and_a_slash_typed_with_shift() {
    let ctx = Context::default();
    let mut seen = Vec::new();
    let events = vec![down(Key::Space), text(" "), key(Key::Num7, Modifiers::SHIFT, true), text("/"), down(Key::J), down(Key::K)];
    run(&ctx, events, |ui| {
        let ctx = ui.ctx().clone();
        in_order(&ctx, || {
            seen.push(keyboard(&ctx));
            After::GoOn
        });
    });
    assert_eq!(seen, [vec!["Space", "' '"], vec!["7", "'/'"], vec!["J"], vec!["K"]]);
}

// spec: KEY-091
// the break: in `in_order` set `left[at] = None` for every shown event
#[test]
fn key_091_what_a_press_leaves_stands_at_its_old_place() {
    let ctx = Context::default();
    let button = Event::PointerButton { pos: Pos2::ZERO, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE };
    let events = vec![down(Key::A), text("a"), button, down(Key::B), text("b"), key(Key::A, Modifiers::NONE, false), down(Key::C), Event::Cut, Event::Paste("p".into()), Event::Copy];
    run(&ctx, events, |ui| {
        let ctx = ui.ctx().clone();
        in_order(&ctx, || {
            ctx.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Key { key: Key::B, .. }) && *e != text("b")));
            After::GoOn
        });
        assert_eq!(ctx.input(|i| names(&i.events)), ["A", "'a'", "button", "up A", "C", "cut", "paste p", "copy"]);
    });
}

// spec: KEY-091
// the break: take the `if slices.len() <= 1` branch out of `in_order`: the input is copied for one press
#[test]
fn key_091_one_press_is_read_on_the_untouched_input() {
    let ctx = Context::default();
    run(&ctx, vec![down(Key::A), text("a")], |ui| {
        let ctx = ui.ctx().clone();
        let before = ctx.input(|i| i.events.as_ptr());
        let mut calls = 0;
        in_order(&ctx, || {
            calls += 1;
            assert_eq!(ctx.input(|i| i.events.as_ptr()), before);
            After::GoOn
        });
        assert_eq!(calls, 1);
    });
}

// spec: KEY-092
// the break: in `bring_back` give back without looking at the focus (drop the `if let Some(wait)` block)
#[test]
fn key_092_a_field_that_takes_the_focus_two_frames_later_gets_every_letter_in_order() {
    let ctx = Context::default();
    let mut value = String::new();
    run(&ctx, vec![down(Key::O), text("o"), down(Key::A), text("a"), Event::Paste("b".into())], |ui| {
        let ctx = ui.ctx().clone();
        bring_back(&ctx);
        in_order(&ctx, || open_on_o(&ctx));
        assert!(keyboard(&ctx).is_empty(), "nobody else reads what follows");
    });
    run(&ctx, vec![text("c")], |ui| {
        bring_back(ui.ctx());
        assert!(keyboard(ui.ctx()).is_empty());
    });
    run(&ctx, vec![], |ui| {
        bring_back(ui.ctx());
        field(ui, &mut value, true);
    });
    run(&ctx, vec![text("d")], |ui| {
        bring_back(ui.ctx());
        field(ui, &mut value, false);
    });
    assert_eq!(value, "abcd");
    assert!(!is_waiting(&ctx));
}

// spec: KEY-092
// the break: set `WAIT_FRAMES` to 200: what was typed is still kept when the frames are over
#[test]
fn key_092_what_waits_for_a_field_that_never_opens_is_dropped_and_later_keys_work() {
    let ctx = Context::default();
    run(&ctx, vec![down(Key::O), text("o"), down(Key::Backspace)], |ui| {
        let ctx = ui.ctx().clone();
        in_order(&ctx, || open_on_o(&ctx));
    });
    for _ in 0..WAIT_FRAMES {
        run(&ctx, vec![down(Key::Delete)], |ui| {
            bring_back(ui.ctx());
            assert!(keyboard(ui.ctx()).is_empty());
        });
    }
    assert!(!is_waiting(&ctx));
    run(&ctx, vec![down(Key::X)], |ui| {
        bring_back(ui.ctx());
        assert_eq!(keyboard(ui.ctx()), ["X"]);
    });
}

// spec: KEY-092
// the break: take the `WindowFocused(false)` return out of `bring_back`
#[test]
fn key_092_what_waits_is_dropped_when_the_window_loses_the_keyboard() {
    let ctx = Context::default();
    run(&ctx, vec![], |ui| {
        opened(ui.ctx());
        let mut rest = TypedAhead::default();
        rest.push(text("a"));
        keep(ui.ctx(), rest);
    });
    run(&ctx, vec![Event::WindowFocused(false)], |ui| bring_back(ui.ctx()));
    assert!(!is_waiting(&ctx));
}

// spec: KEY-092
// the break: make `split_leaving` return `TypedAhead::default()`: Enter arrives with the text
#[test]
fn key_092_enter_after_typed_text_waits_until_the_field_has_the_text() {
    let ctx = Context::default();
    let mut value = String::new();
    run(&ctx, vec![], |ui| {
        opened(ui.ctx());
        let mut rest = TypedAhead::default();
        for e in [text("ab"), down(Key::Enter), text("c")] {
            rest.push(e);
        }
        keep(ui.ctx(), rest);
        field(ui, &mut value, true);
    });
    run(&ctx, vec![text("d")], |ui| {
        bring_back(ui.ctx());
        assert_eq!(keyboard(ui.ctx()), ["'ab'"]);
        field(ui, &mut value, false);
    });
    run(&ctx, vec![], |ui| {
        bring_back(ui.ctx());
        assert_eq!(keyboard(ui.ctx()), ["Enter", "'c'", "'d'"]);
    });
    assert_eq!(value, "ab");
}

// spec: KEY-091
// the break: in `keep` push `rest` behind what is kept: the later press comes first
#[test]
fn key_091_a_rest_kept_goes_in_front_of_what_was_typed_later() {
    let ctx = Context::default();
    run(&ctx, vec![], |ui| {
        for k in [Key::B, Key::A] {
            let mut rest = TypedAhead::default();
            rest.push(down(k));
            keep(ui.ctx(), rest);
        }
    });
    run(&ctx, vec![down(Key::C)], |ui| {
        bring_back(ui.ctx());
        assert_eq!(keyboard(ui.ctx()), ["A", "B", "C"]);
    });
}

// spec: KEY-092
// the break: take the `move_focus` line out of `wait_from`: the Tab of the frame takes the focus off the field
#[test]
fn key_092_a_tab_of_the_opening_frame_does_not_take_the_focus_off_the_field() {
    let ctx = Context::default();
    let mut value = String::new();
    run(&ctx, vec![down(Key::Tab)], |ui| {
        opened(ui.ctx());
        ui.ctx().memory_mut(|m| m.request_focus(Id::unique("field")));
        field(ui, &mut value, false);
    });
    assert_eq!(ctx.memory(|m| m.focused()), Some(Id::unique("field")));
}

// spec: KEY-091
// the break: in `read_with` run `act` without replacing `i.modifiers`: the Ctrl let go after the key reads as not held
#[test]
fn key_091_each_press_is_read_with_the_modifiers_held_at_it() {
    let ctx = Context::default();
    let ctrl = Modifiers::COMMAND;
    let none = Modifiers::NONE;
    // Ctrl down, O, Ctrl up; R, then Ctrl down; both in one frame; and a text alone says nothing about them
    for (events, frame, read) in [
        (vec![key(Key::O, ctrl, true)], none, vec![ctrl]),
        (vec![down(Key::R), text("r")], ctrl, vec![none]),
        (vec![key(Key::O, ctrl, true), down(Key::R), text("r")], none, vec![ctrl, none]),
        (vec![down(Key::R), text("r"), key(Key::O, ctrl, true)], ctrl, vec![none, ctrl]),
        (vec![text("x")], ctrl, vec![ctrl]),
    ] {
        let mut seen = Vec::new();
        let events = [vec![Event::ModifiersChanged(frame)], events].concat();
        let mut out = ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
            let ctx = ui.ctx().clone();
            in_order(&ctx, || {
                seen.push(ctx.input(|i| i.modifiers));
                After::GoOn
            });
            assert_eq!(ctx.input(|i| i.modifiers), frame, "the frame's own value stands again");
        });
        out.textures_delta.clear();
        assert_eq!(seen, read);
    }
}

// spec: KEY-091
// the break: in `slices` take the `is_repeat_of` arm out: every repeat is a press of its own
#[test]
fn key_091_the_repeats_of_a_held_key_are_one_press_with_it() {
    let ctx = Context::default();
    let mut seen = Vec::new();
    // egui marks a key pressed again without a release as a repeat
    let events = vec![down(Key::D), text("d"), down(Key::D), text("d"), down(Key::D), text("d"), down(Key::J)];
    run(&ctx, events, |ui| {
        let ctx = ui.ctx().clone();
        in_order(&ctx, || {
            seen.push(keyboard(&ctx).len());
            After::GoOn
        });
    });
    assert_eq!(seen, [6, 1]);
}

// spec: KEY-092
// the break: take the `move_focus` line out of `bring_back`: the Tab moves the focus and ends the wait
#[test]
fn key_092_a_tab_while_waiting_does_not_move_the_focus_to_another_widget() {
    let ctx = Context::default();
    let buttons = |ui: &mut Ui, focus: bool| {
        let first = ui.button("first");
        let _ = ui.button("second");
        if focus {
            first.request_focus();
        }
    };
    run(&ctx, vec![], |ui| buttons(ui, true));
    run(&ctx, vec![], |ui| {
        opened(ui.ctx());
        let mut rest = TypedAhead::default();
        rest.push(text("a"));
        keep(ui.ctx(), rest);
        buttons(ui, false);
    });
    let from = ctx.memory(|m| m.focused());
    run(&ctx, vec![down(Key::Tab)], |ui| {
        bring_back(ui.ctx());
        buttons(ui, false);
    });
    assert_eq!(ctx.memory(|m| m.focused()), from);
    assert!(is_waiting(&ctx));
}

// spec: KEY-092
// the break: make `taken` or `forget` return at once
#[test]
fn key_092_taken_gives_back_in_the_next_frame_and_forget_drops() {
    let ctx = Context::default();
    for (dropped, expected) in [(false, vec!["'a'"]), (true, vec![])] {
        run(&ctx, vec![], |ui| {
            opened(ui.ctx());
            let mut rest = TypedAhead::default();
            rest.push(text("a"));
            keep(ui.ctx(), rest);
            if dropped {
                forget(ui.ctx());
            } else {
                taken(ui.ctx());
            }
        });
        run(&ctx, vec![], |ui| {
            bring_back(ui.ctx());
            assert_eq!(keyboard(ui.ctx()), expected);
        });
        assert!(!is_waiting(&ctx));
    }
}

// spec: KEY-091, KEY-092
// the break: in `bring_back` drop `store.until_focus.is_some() &&`: the text behind the chord is lost with the window
#[test]
fn key_091_text_behind_a_chord_arrives_though_the_window_lost_the_keyboard() {
    let ctx = Context::default();
    run(&ctx, vec![], |ui| {
        let mut rest = TypedAhead::default();
        rest.push(text("hello"));
        keep(ui.ctx(), rest);
    });
    run(&ctx, vec![Event::WindowFocused(false)], |ui| {
        bring_back(ui.ctx());
        assert_eq!(keyboard(ui.ctx()), ["'hello'"]);
    });
}

// spec: KEY-091
// the break: set `LIMIT` to 256: the end of the long text is dropped
#[test]
fn key_091_a_long_text_behind_a_chord_arrives_whole_and_in_order() {
    let ctx = Context::default();
    let typed: Vec<String> = (0..600).map(|n| format!("'{n}'")).collect();
    run(&ctx, vec![], |ui| {
        let mut rest = TypedAhead::default();
        for n in 0..600 {
            rest.push(text(&n.to_string()));
        }
        keep(ui.ctx(), rest);
    });
    run(&ctx, vec![], |ui| {
        bring_back(ui.ctx());
        assert_eq!(keyboard(ui.ctx()), typed);
    });
}

// spec: KEY-092
// the break: empty the body of `end_frame`: the Esc of the second frame is kept and nothing sees it
#[test]
fn key_092_esc_right_after_a_field_opened_acts_in_that_frame() {
    let ctx = Context::default();
    let mut value = String::new();
    run(&ctx, vec![], |ui| {
        let ctx = ui.ctx().clone();
        opened(&ctx);
        field(ui, &mut value, true);
        end_frame(&ctx);
    });
    run(&ctx, vec![down(Key::Escape)], |ui| {
        let ctx = ui.ctx().clone();
        bring_back(&ctx);
        assert_eq!(keyboard(&ctx), ["Escape"]);
        field(ui, &mut value, false);
        end_frame(&ctx);
    });
    assert!(!is_waiting(&ctx));
}

// spec: KEY-092
// the break: empty the body of `end_frame`: the "a" and the Esc wait for a focus that does not come back
#[test]
fn key_092_what_was_typed_before_an_esc_goes_into_the_field_and_the_esc_follows() {
    let ctx = Context::default();
    let mut value = String::new();
    run(&ctx, vec![down(Key::O), text("o"), down(Key::A), text("a")], |ui| {
        let ctx = ui.ctx().clone();
        bring_back(&ctx);
        in_order(&ctx, || open_on_o(&ctx));
        field(ui, &mut value, true);
        end_frame(&ctx);
    });
    run(&ctx, vec![down(Key::Escape)], |ui| {
        let ctx = ui.ctx().clone();
        bring_back(&ctx);
        assert_eq!(keyboard(&ctx), ["A", "'a'"], "the Esc is not read before the text");
        field(ui, &mut value, false);
        end_frame(&ctx);
    });
    assert_eq!(value, "a");
    run(&ctx, vec![], |ui| {
        let ctx = ui.ctx().clone();
        bring_back(&ctx);
        assert_eq!(keyboard(&ctx), ["Escape"]);
        field(ui, &mut value, false);
        end_frame(&ctx);
    });
    assert!(!is_waiting(&ctx));
}
