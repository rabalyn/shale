//! The decision of the key overlay, without a window (KEY-083 to KEY-086): counted frames and a time that the test sets, no clock.

use super::model::{Input, OverlayState, Press, VimSnap, FADE, LIFE, MAX_CHIPS, RUN_SHOWN};
use crate::vim::Mode;
use eframe::egui::{Event, ImeEvent, Key, Modifiers};

fn press(key: Key, mods: Modifiers) -> Press {
    Press { key, mods }
}

fn plain(key: Key) -> Press {
    press(key, Modifiers::NONE)
}

/// One frame without vim and without a sequence.
fn frame(s: &mut OverlayState, presses: &[Press], now: f64) {
    s.feed(&keys(presses), None, None, false, false, now);
}

fn keys(presses: &[Press]) -> Vec<Input> {
    presses.iter().copied().map(Input::Key).collect()
}

fn text(t: &str) -> Input {
    Input::Text(t.to_string())
}

/// A frame in which `t` was typed (no vim, no sequence).
fn typed(s: &mut OverlayState, t: &str, now: f64) {
    s.feed(&[text(t)], None, None, false, false, now);
}

fn vim(mode: Mode, pending: &str, finished: u64, last: Option<&str>) -> VimSnap {
    VimSnap { mode, pending: pending.into(), finished, last: last.map(str::to_string) }
}

// spec: KEY-083
#[test]
fn key_083_chords_become_chips_in_order_in_the_notation_of_the_app() {
    let mut s = OverlayState::default();
    frame(&mut s, &[press(Key::S, Modifiers::COMMAND)], 0.0);
    frame(&mut s, &[plain(Key::Escape)], 0.1);
    frame(&mut s, &[press(Key::Tab, Modifiers::SHIFT)], 0.2);
    frame(&mut s, &[plain(Key::ArrowDown), press(Key::P, Modifiers::COMMAND | Modifiers::SHIFT)], 0.3);
    assert_eq!(s.chip_texts(), ["Ctrl+S", "Esc", "Shift+Tab", "↓", "Ctrl+Shift+P"]);
}

// spec: KEY-083
#[test]
fn key_083_a_mac_reads_cmd_and_opt() {
    let mut s = OverlayState::default();
    s.feed(&keys(&[press(Key::S, Modifiers::COMMAND | Modifiers::ALT)]), None, None, false, true, 0.0);
    assert_eq!(s.chip_texts(), ["Cmd+Opt+S"]);
}

// spec: KEY-083
#[test]
fn key_083_at_most_five_chips_stay_and_the_oldest_go_first() {
    let mut s = OverlayState::default();
    for (n, key) in [Key::F1, Key::F2, Key::F3, Key::F4, Key::F5, Key::F6, Key::F7].into_iter().enumerate() {
        frame(&mut s, &[plain(key)], n as f64 * 0.01);
    }
    assert_eq!(MAX_CHIPS, 5);
    assert_eq!(s.chip_texts(), ["F3", "F4", "F5", "F6", "F7"]);
}

// spec: KEY-083
#[test]
fn key_083_a_chip_fades_and_goes_after_the_time_of_the_app() {
    let mut s = OverlayState::default();
    frame(&mut s, &[plain(Key::Enter)], 10.0);
    let at = |s: &OverlayState, t: f64| s.view(None, None, false, t).chips;
    let full = at(&s, 10.0);
    assert_eq!(full.len(), 1);
    assert_eq!(full[0].1, 1.0, "a new chip is fully shown");
    let faded = at(&s, 10.0 + LIFE - FADE / 2.0);
    assert_eq!(faded.len(), 1);
    assert!(faded[0].1 > 0.0 && faded[0].1 < 1.0, "half way through the fade: {}", faded[0].1);
    assert!(at(&s, 10.0 + LIFE).is_empty(), "gone at the end of its life");
    // the next frame past the end also forgets it
    frame(&mut s, &[], 10.0 + LIFE + 0.01);
    assert!(s.chip_texts().is_empty());
}

// spec: KEY-085
#[test]
fn key_085_a_run_of_typed_text_is_one_growing_chip_with_spaces() {
    let mut s = OverlayState::default();
    // the key-down events of the letters add nothing: the text events are what was typed
    s.feed(&[Input::Key(plain(Key::H)), text("h")], None, None, false, false, 0.0);
    typed(&mut s, "i", 0.1);
    typed(&mut s, " ", 0.2);
    s.feed(&[text("t"), text("o")], None, None, false, false, 0.3);
    s.feed(&[Input::Key(press(Key::A, Modifiers::SHIFT)), text("Ä")], None, None, false, false, 0.4);
    s.feed(&Input::of_events(&[Event::Ime(ImeEvent::Commit("ü".into()))]), None, None, false, false, 0.5);
    assert_eq!(s.chip_texts(), ["hi toÄü"], "one chip; Shift does not end the run");
}

// spec: KEY-085
#[test]
fn key_085_text_and_ime_events_make_inputs_and_a_paste_is_a_chord_not_text() {
    let events = [Event::Text("a".into()), Event::Ime(ImeEvent::Commit("é".into())), Event::Ime(ImeEvent::Preedit { text: "é".into(), active_range_chars: None }), Event::Paste("secret words".into()), Event::Copy, Event::Cut];
    assert_eq!(Input::of_events(&events), [text("a"), text("é"), Input::Key(press(Key::V, Modifiers::COMMAND)), Input::Key(press(Key::C, Modifiers::COMMAND)), Input::Key(press(Key::X, Modifiers::COMMAND))]);
    let mut s = OverlayState::default();
    typed(&mut s, "ab", 0.0);
    s.feed(&Input::of_events(&events[3..4]), None, None, false, false, 0.1);
    assert_eq!(s.chip_texts(), ["ab", "Ctrl+V"], "the pasted words are not shown");
}

// spec: KEY-085
#[test]
fn key_085_inputs_come_from_key_down_events_without_repeats_or_modifier_keys_and_from_text_events() {
    let key = |key, pressed, repeat| Event::Key { key, physical_key: None, pressed, repeat, modifiers: Modifiers::NONE };
    let events = [key(Key::Enter, true, false), key(Key::Enter, false, false), key(Key::Tab, true, true), key(Key::ShiftLeft, true, false), Event::Text("x".into())];
    assert_eq!(Input::of_events(&events), [Input::Key(plain(Key::Enter)), text("x")]);
}

// spec: KEY-085
#[test]
fn key_085_a_chord_or_named_key_ends_the_run_and_the_next_typing_starts_a_new_chip() {
    let mut s = OverlayState::default();
    typed(&mut s, "ab", 0.0);
    frame(&mut s, &[plain(Key::Backspace)], 0.1);
    typed(&mut s, "c", 0.2);
    frame(&mut s, &[press(Key::S, Modifiers::COMMAND)], 0.3);
    typed(&mut s, "d", 0.4);
    assert_eq!(s.chip_texts(), ["ab", "Backspace", "c", "Ctrl+S", "d"]);
    // the order inside one frame counts: text, then Enter, then text
    let mut s = OverlayState::default();
    s.feed(&[text("x"), Input::Key(plain(Key::Enter)), text("y")], None, None, false, false, 0.0);
    assert_eq!(s.chip_texts(), ["x", "Enter", "y"]);
}

// spec: KEY-085
#[test]
fn key_085_a_chord_that_leaves_text_behind_shows_the_chord_only() {
    let mut s = OverlayState::default();
    s.feed(&[Input::Key(press(Key::E, Modifiers::ALT)), text("´")], None, None, false, true, 0.0);
    assert_eq!(s.chip_texts(), ["Opt+E"]);
}

// spec: KEY-085
#[test]
fn key_085_a_long_run_shows_its_last_characters_cut_at_the_front_with_an_ellipsis() {
    let mut s = OverlayState::default();
    let exact = "a".repeat(RUN_SHOWN);
    typed(&mut s, &exact, 0.0);
    assert_eq!(s.chip_texts(), [exact], "as long as the limit: no cut");
    typed(&mut s, "b", 0.1);
    assert_eq!(s.chip_texts(), [format!("…{}b", "a".repeat(RUN_SHOWN - 1))]);
    // far longer than what is kept: still the last characters, and still one chip
    for n in 0..200 {
        typed(&mut s, "xyz", 0.2 + f64::from(n) * 1e-4);
    }
    typed(&mut s, "END", 0.5);
    let chips = s.chip_texts();
    assert_eq!(chips.len(), 1);
    assert_eq!(chips[0].chars().count(), RUN_SHOWN + 1);
    assert!(chips[0].starts_with('…') && chips[0].ends_with("xyzEND"), "{chips:?}");
}

// spec: KEY-085, KEY-083
#[test]
fn key_085_the_text_chip_counts_among_the_five_and_each_character_restarts_its_fade() {
    let mut s = OverlayState::default();
    for (n, key) in [Key::F1, Key::F2, Key::F3, Key::F4].into_iter().enumerate() {
        frame(&mut s, &[plain(key)], n as f64 * 0.01);
    }
    typed(&mut s, "a", 0.05);
    typed(&mut s, "b", 0.06);
    assert_eq!(s.chip_texts(), ["F1", "F2", "F3", "F4", "ab"]);
    frame(&mut s, &[plain(Key::F5)], 0.07);
    assert_eq!(s.chip_texts(), ["F2", "F3", "F4", "ab", "F5"], "the oldest goes; the text chip is one of the five");
    // typing late in the life of the run keeps it
    let mut s = OverlayState::default();
    typed(&mut s, "a", 0.0);
    typed(&mut s, "b", LIFE - 0.1);
    let alive = |s: &OverlayState, t: f64| s.view(None, None, false, t).chips.len();
    assert_eq!(alive(&s, LIFE + 0.5), 1, "the second character restarted the 2 seconds");
    assert_eq!(alive(&s, LIFE - 0.1 + LIFE), 0);
    typed(&mut s, "c", LIFE + 0.5);
    assert_eq!(s.chip_texts(), ["abc"], "still the same run: it had not run out");
    // a run that ran out is gone, and typing then starts a new one
    typed(&mut s, "d", 10.0);
    assert_eq!(s.chip_texts(), ["d"]);
}

// spec: KEY-085, KEY-084
#[test]
fn key_085_vim_insert_typing_is_a_run_and_normal_mode_keys_are_commands_not_typing() {
    let mut s = OverlayState::default();
    s.feed(&[], Some(&vim(Mode::Normal, "", 1, None)), None, false, false, 0.0);
    // `x` in normal mode: a text event too, but a command (one chip from vim), not typing
    s.feed(&[Input::Key(plain(Key::X)), text("x")], Some(&vim(Mode::Normal, "", 2, Some("x"))), None, false, false, 0.1);
    assert_eq!(s.chip_texts(), ["x"]);
    // `i` goes to insert mode: the frame began in normal mode, so its text is the command
    s.feed(&[Input::Key(plain(Key::I)), text("i")], Some(&vim(Mode::Insert, "", 3, Some("i"))), None, false, false, 0.2);
    assert_eq!(s.chip_texts(), ["x", "i"]);
    let insert = vim(Mode::Insert, "", 3, Some("i"));
    s.feed(&[Input::Key(plain(Key::H)), text("h")], Some(&insert), None, false, false, 0.3);
    s.feed(&[Input::Key(plain(Key::I)), text("i")], Some(&insert), None, false, false, 0.4);
    assert_eq!(s.chip_texts(), ["x", "i", "hi"], "typing in insert mode is one run");
    // Esc is a named key and ends the run; back in normal mode the keys are commands again
    s.feed(&[Input::Key(plain(Key::Escape))], Some(&vim(Mode::Normal, "", 3, None)), None, false, false, 0.5);
    s.feed(&[Input::Key(plain(Key::J)), text("j")], Some(&vim(Mode::Normal, "", 4, Some("j"))), None, false, false, 0.6);
    assert_eq!(s.chip_texts(), ["x", "i", "hi", "Esc", "j"]);
    // an operator being typed is no text either
    s.feed(&[Input::Key(plain(Key::D)), text("d")], Some(&vim(Mode::Normal, "d", 4, None)), None, false, false, 0.7);
    assert_eq!(s.chip_texts(), ["x", "i", "hi", "Esc", "j"]);
}

// spec: KEY-085
#[test]
fn key_085_the_keys_of_a_keymap_sequence_are_not_typing() {
    let mut s = OverlayState::default();
    s.feed(&[Input::Key(plain(Key::Space)), text(" ")], None, Some("Space"), false, false, 0.0);
    s.feed(&[Input::Key(plain(Key::F)), text("f")], None, Some("Space f"), false, false, 0.1);
    s.feed(&[Input::Key(plain(Key::F)), text("f")], None, None, false, false, 0.2);
    assert_eq!(s.chip_texts(), ["Space f f"]);
}

// spec: KEY-083
#[test]
fn key_083_a_sequence_of_the_keymap_is_one_chip_when_it_ends_and_shown_while_it_waits() {
    let mut s = OverlayState::default();
    s.feed(&keys(&[plain(Key::Space)]), None, Some("Space"), false, false, 0.0);
    assert_eq!(s.view(None, Some("Space"), false, 0.0).status.as_deref(), Some("Space …"));
    s.feed(&keys(&[plain(Key::F)]), None, Some("Space f"), false, false, 0.1);
    assert!(s.chip_texts().is_empty());
    s.feed(&keys(&[plain(Key::F)]), None, None, false, false, 0.2);
    assert_eq!(s.chip_texts(), ["Space f f"]);
    assert_eq!(s.view(None, None, false, 0.2).status, None);
}

// spec: KEY-083
#[test]
fn key_083_a_sequence_of_chords_replaces_the_chips_of_its_keys() {
    let mut s = OverlayState::default();
    s.feed(&keys(&[press(Key::K, Modifiers::COMMAND)]), None, Some("Ctrl+K"), false, false, 0.0);
    assert_eq!(s.chip_texts(), ["Ctrl+K"]);
    s.feed(&keys(&[press(Key::Num0, Modifiers::COMMAND)]), None, None, false, false, 0.1);
    assert_eq!(s.chip_texts(), ["Ctrl+K Ctrl+0"]);
}

// spec: KEY-084
#[test]
fn key_084_the_mode_shows_with_the_keys_of_a_command_while_it_builds() {
    let s = OverlayState::default();
    let status = |v: &VimSnap| s.view(Some(v), None, false, 0.0).status;
    assert_eq!(status(&vim(Mode::Normal, "", 0, None)).as_deref(), Some("NORMAL"));
    assert_eq!(status(&vim(Mode::Normal, "2", 0, None)).as_deref(), Some("NORMAL  2"), "a count is shown while pending");
    assert_eq!(status(&vim(Mode::Normal, "d2", 0, None)).as_deref(), Some("NORMAL  d2"));
    assert_eq!(status(&vim(Mode::Normal, ":42", 0, None)).as_deref(), Some("NORMAL  :42"));
    assert_eq!(status(&vim(Mode::Insert, "", 0, None)).as_deref(), Some("INSERT"));
    assert_eq!(status(&vim(Mode::Visual, "", 0, None)).as_deref(), Some("VISUAL"));
    assert_eq!(status(&vim(Mode::VisualLine, "", 0, None)).as_deref(), Some("V-LINE"));
}

// spec: KEY-084
#[test]
fn key_084_a_finished_vim_command_is_one_chip_in_place_of_its_keys() {
    let mut s = OverlayState::default();
    // the first frame with vim only sets the baseline
    s.feed(&keys(&[]), Some(&vim(Mode::Normal, "", 5, Some("old"))), None, false, false, 0.0);
    assert!(s.chip_texts().is_empty());
    // the keys d and w are no chips of their own; the command is done at w
    s.feed(&keys(&[plain(Key::D)]), Some(&vim(Mode::Normal, "d", 5, None)), None, false, false, 0.1);
    s.feed(&keys(&[plain(Key::W)]), Some(&vim(Mode::Normal, "", 6, Some("d2w"))), None, false, false, 0.2);
    assert_eq!(s.chip_texts(), ["d2w"]);
    // the same command again is seen again; Ctrl+O that vim took is its own notation, not "Ctrl+O"
    s.feed(&keys(&[plain(Key::W)]), Some(&vim(Mode::Normal, "", 7, Some("d2w"))), None, false, false, 0.3);
    s.feed(&keys(&[press(Key::O, Modifiers::COMMAND)]), Some(&vim(Mode::Normal, "", 8, Some("<C-o>"))), None, false, false, 0.4);
    assert_eq!(s.chip_texts(), ["d2w", "d2w", "<C-o>"]);
}

// spec: KEY-084
#[test]
fn key_084_an_app_chord_that_vim_did_not_take_stays_a_chord() {
    let mut s = OverlayState::default();
    s.feed(&keys(&[]), Some(&vim(Mode::Normal, "", 3, Some("dd"))), None, false, false, 0.0);
    s.feed(&keys(&[press(Key::S, Modifiers::COMMAND)]), Some(&vim(Mode::Normal, "", 3, Some("dd"))), None, false, false, 0.1);
    assert_eq!(s.chip_texts(), ["Ctrl+S"], "no new command: the old one is not shown again");
}

// spec: KEY-086
#[test]
fn key_086_a_secret_frame_shows_nothing_drops_the_run_and_leaves_nothing() {
    let mut s = OverlayState::default();
    frame(&mut s, &[plain(Key::Escape)], 0.0);
    typed(&mut s, "before", 0.05);
    s.feed(&[Input::Key(press(Key::V, Modifiers::COMMAND)), Input::Key(plain(Key::Enter)), text("hunter2")], None, None, true, false, 0.1);
    assert!(s.chip_texts().is_empty(), "the chips from before are gone too");
    assert!(s.view(None, None, true, 0.1).is_empty());
    let v = vim(Mode::Insert, "", 1, None);
    assert!(s.view(Some(&v), Some("Space"), true, 0.1).is_empty(), "no mode badge either");
    // after it: only what is pressed then
    frame(&mut s, &[plain(Key::Tab)], 0.2);
    typed(&mut s, "after", 0.3);
    assert_eq!(s.chip_texts(), ["Tab", "after"], "a run that started before the secret is dropped; the next one is new");
}

// spec: KEY-086
#[test]
fn key_086_a_command_finished_in_a_secret_frame_is_not_shown_afterwards() {
    let mut s = OverlayState::default();
    s.feed(&keys(&[]), Some(&vim(Mode::Normal, "", 1, None)), None, false, false, 0.0);
    s.feed(&keys(&[plain(Key::D)]), Some(&vim(Mode::Normal, "", 2, Some("dd"))), None, true, false, 0.1);
    s.feed(&keys(&[]), Some(&vim(Mode::Normal, "", 2, Some("dd"))), None, false, false, 0.2);
    assert!(s.chip_texts().is_empty());
}
