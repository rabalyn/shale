use super::*;

fn key(key: Key, held: Modifiers, repeat: bool) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat, modifiers: held }
}

fn down(k: Key) -> Event {
    key(k, Modifiers::NONE, false)
}

fn text(t: &str) -> Event {
    Event::Text(t.to_string())
}

fn chord(k: Key) -> Chord {
    Chord::new(Modifiers::NONE, k)
}

/// Takes all presses of `chords`, one at a time, and says which they were.
fn take_all(events: &mut Vec<Event>, chords: &[(u8, Chord)]) -> Vec<u8> {
    let mut found = Vec::new();
    while let Some((at, what, c)) = first_press(events, chords) {
        take_press(events, at, c);
        found.push(what);
    }
    found
}

// spec: EXT-602
#[test]
fn ext_602_presses_are_taken_in_the_order_typed_with_their_characters() {
    let mut events = vec![down(Key::B), text("b"), down(Key::Space), text(" "), down(Key::X), text("x"), down(Key::A), text("a")];
    let found = take_all(&mut events, &[(1, chord(Key::A)), (2, chord(Key::Space)), (3, chord(Key::B))]);
    assert_eq!(found, [3, 2, 1], "not in the order typed");
    assert_eq!(events, [down(Key::X), text("x")]);
}

// spec: EXT-602
#[test]
fn ext_602_a_slash_counts_as_a_text_without_its_key() {
    let slash = [(1, chord(Key::Slash))];
    let mut events = vec![text("/"), text("o")];
    assert_eq!(take_all(&mut events, &slash), [1]);
    assert_eq!(events, [text("o")]);
    let mut german = vec![key(Key::Num7, Modifiers::SHIFT, false), text("/"), text("o")];
    assert_eq!(first_press(&german, &slash).map(|(at, ..)| at), Some(1));
    assert_eq!(take_all(&mut german, &slash), [1]);
    assert_eq!(german.last(), Some(&text("o")));
}

// spec: EXT-602
#[test]
fn ext_602_a_chord_with_a_modifier_is_only_that_and_a_repeat_is_a_press() {
    let shift_a = Chord::new(Modifiers::SHIFT, Key::A);
    let undo = Chord::new(Modifiers::COMMAND, Key::Z);
    let chords = [(1, chord(Key::A)), (2, shift_a), (3, undo), (4, chord(Key::J))];
    let ctrl = Modifiers { ctrl: true, command: true, ..Modifiers::default() };
    let mut events = vec![key(Key::A, Modifiers::SHIFT, false), text("A"), key(Key::Z, ctrl, false), down(Key::J), text("j"), key(Key::J, Modifiers::NONE, true), text("j")];
    assert_eq!(take_all(&mut events, &chords), [2, 3, 4, 4]);
    assert!(events.is_empty(), "{events:?}");
}

// spec: EXT-602
#[test]
fn ext_602_held_presses_come_back_in_their_places() {
    let typed = vec![down(Key::A), text("a"), down(Key::X), text("x"), down(Key::Space), text(" ")];
    let ctx = Context::default();
    let chords = [(1, chord(Key::A)), (2, chord(Key::Space))];
    ctx.input_mut(|input| {
        input.events = typed.clone();
        let held = Held::take(input, |i| {
            let Some((at, _, c)) = first_press(&i.events, &chords) else { return false };
            take_press(&mut i.events, at, c);
            true
        });
        assert_eq!(input.events, [down(Key::X), text("x")]);
        held.give_back(input);
        assert_eq!(input.events, typed);
    });
}

// spec: EXT-602
#[test]
fn ext_602_what_follows_the_opening_press_is_kept_and_a_later_save_waits() {
    let ctx = Context::default();
    ctx.input_mut(|i| i.events = vec![down(Key::B), text("m"), down(Key::Enter)]);
    hand_over(&ctx, Id::unique("field"), 1);
    ctx.input_mut(|i| {
        assert_eq!(i.events, [text("m"), down(Key::Enter)]);
        assert!(!typed_before(&i.events, 0) && typed_before(&i.events, 1));
        let later = split_later(i, 1);
        assert_eq!(i.events, [text("m")]);
        i.events = vec![text("z")];
        put_first(i, later);
        assert_eq!(i.events, [down(Key::Enter), text("z")]);
    });
    assert_eq!(ctx.memory(|m| m.focused()), Some(Id::unique("field")));
}
