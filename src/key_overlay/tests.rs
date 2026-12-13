//! The decision of the key overlay, without a window (KEY-083 to KEY-086): counted frames and a time that the test sets, no clock.

use super::model::{OverlayState, Press, VimSnap, FADE, LIFE, MAX_CHIPS};
use crate::vim::Mode;
use eframe::egui::{Event, Key, Modifiers};

fn press(key: Key, mods: Modifiers) -> Press {
    Press { key, mods }
}

fn plain(key: Key) -> Press {
    press(key, Modifiers::NONE)
}

/// One frame without vim and without a sequence.
fn frame(s: &mut OverlayState, presses: &[Press], now: f64) {
    s.feed(presses, None, None, false, false, now);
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
    s.feed(&[press(Key::S, Modifiers::COMMAND | Modifiers::ALT)], None, None, false, true, 0.0);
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
fn key_085_typed_text_gives_no_chips_but_named_keys_and_chords_do() {
    let mut s = OverlayState::default();
    frame(&mut s, &[plain(Key::A), plain(Key::Num1), press(Key::B, Modifiers::SHIFT), plain(Key::Space), plain(Key::Comma)], 0.0);
    assert!(s.chip_texts().is_empty(), "letters, digits, signs and Space are text");
    frame(&mut s, &[plain(Key::Backspace), plain(Key::Tab), press(Key::A, Modifiers::ALT)], 0.1);
    assert_eq!(s.chip_texts().len(), 3, "{:?}", s.chip_texts());
}

// spec: KEY-083
#[test]
fn key_085_presses_come_from_key_down_events_without_repeats_or_modifier_keys() {
    let key = |key, pressed, repeat| Event::Key { key, physical_key: None, pressed, repeat, modifiers: Modifiers::NONE };
    let events = [key(Key::Enter, true, false), key(Key::Enter, false, false), key(Key::Tab, true, true), key(Key::ShiftLeft, true, false), Event::Text("x".into())];
    assert_eq!(Press::of_events(&events), [plain(Key::Enter)]);
}

// spec: KEY-083
#[test]
fn key_083_a_sequence_of_the_keymap_is_one_chip_when_it_ends_and_shown_while_it_waits() {
    let mut s = OverlayState::default();
    s.feed(&[plain(Key::Space)], None, Some("Space"), false, false, 0.0);
    assert_eq!(s.view(None, Some("Space"), false, 0.0).status.as_deref(), Some("Space …"));
    s.feed(&[plain(Key::F)], None, Some("Space f"), false, false, 0.1);
    assert!(s.chip_texts().is_empty());
    s.feed(&[plain(Key::F)], None, None, false, false, 0.2);
    assert_eq!(s.chip_texts(), ["Space f f"]);
    assert_eq!(s.view(None, None, false, 0.2).status, None);
}

// spec: KEY-083
#[test]
fn key_083_a_sequence_of_chords_replaces_the_chips_of_its_keys() {
    let mut s = OverlayState::default();
    s.feed(&[press(Key::K, Modifiers::COMMAND)], None, Some("Ctrl+K"), false, false, 0.0);
    assert_eq!(s.chip_texts(), ["Ctrl+K"]);
    s.feed(&[press(Key::Num0, Modifiers::COMMAND)], None, None, false, false, 0.1);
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
    s.feed(&[], Some(&vim(Mode::Normal, "", 5, Some("old"))), None, false, false, 0.0);
    assert!(s.chip_texts().is_empty());
    // d, 2 and w are typed text for the overlay; the command is done at w
    s.feed(&[plain(Key::D)], Some(&vim(Mode::Normal, "d", 5, None)), None, false, false, 0.1);
    s.feed(&[plain(Key::W)], Some(&vim(Mode::Normal, "", 6, Some("d2w"))), None, false, false, 0.2);
    assert_eq!(s.chip_texts(), ["d2w"]);
    // the same command again is seen again; Ctrl+O that vim took is its own notation, not "Ctrl+O"
    s.feed(&[plain(Key::W)], Some(&vim(Mode::Normal, "", 7, Some("d2w"))), None, false, false, 0.3);
    s.feed(&[press(Key::O, Modifiers::COMMAND)], Some(&vim(Mode::Normal, "", 8, Some("<C-o>"))), None, false, false, 0.4);
    assert_eq!(s.chip_texts(), ["d2w", "d2w", "<C-o>"]);
}

// spec: KEY-084
#[test]
fn key_084_an_app_chord_that_vim_did_not_take_stays_a_chord() {
    let mut s = OverlayState::default();
    s.feed(&[], Some(&vim(Mode::Normal, "", 3, Some("dd"))), None, false, false, 0.0);
    s.feed(&[press(Key::S, Modifiers::COMMAND)], Some(&vim(Mode::Normal, "", 3, Some("dd"))), None, false, false, 0.1);
    assert_eq!(s.chip_texts(), ["Ctrl+S"], "no new command: the old one is not shown again");
}

// spec: KEY-086
#[test]
fn key_086_a_secret_frame_shows_nothing_and_leaves_nothing() {
    let mut s = OverlayState::default();
    frame(&mut s, &[plain(Key::Escape)], 0.0);
    s.feed(&[press(Key::V, Modifiers::COMMAND), plain(Key::Enter)], None, None, true, false, 0.1);
    assert!(s.chip_texts().is_empty(), "the chips from before are gone too");
    assert!(s.view(None, None, true, 0.1).is_empty());
    let v = vim(Mode::Insert, "", 1, None);
    assert!(s.view(Some(&v), Some("Space"), true, 0.1).is_empty(), "no mode badge either");
    // after it: only what is pressed then
    frame(&mut s, &[plain(Key::Tab)], 0.2);
    assert_eq!(s.chip_texts(), ["Tab"]);
}

// spec: KEY-086
#[test]
fn key_086_a_command_finished_in_a_secret_frame_is_not_shown_afterwards() {
    let mut s = OverlayState::default();
    s.feed(&[], Some(&vim(Mode::Normal, "", 1, None)), None, false, false, 0.0);
    s.feed(&[plain(Key::D)], Some(&vim(Mode::Normal, "", 2, Some("dd"))), None, true, false, 0.1);
    s.feed(&[], Some(&vim(Mode::Normal, "", 2, Some("dd"))), None, false, false, 0.2);
    assert!(s.chip_texts().is_empty());
}
