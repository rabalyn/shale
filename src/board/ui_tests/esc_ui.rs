//! Esc closes the innermost layer (KEY-062, #786): a picture shown fullscreen over the peek of a card.

use super::W;
use crate::media::embed::Full;
use eframe::egui::{Key, Modifiers};
use std::path::PathBuf;

// spec: KEY-062, BOARD-012
#[test]
fn key_062_esc_closes_the_fullscreen_view_over_the_peek_first_and_the_peek_with_the_second_press() {
    let mut w = W::board();
    w.click("Beta");
    assert!(w.app.boards.peek.is_some(), "the peek is open");
    // a picture or video of the peek's note is shown fullscreen
    w.app.boards.peek.as_mut().unwrap().editor.embeds.full = Some(Full::Video(PathBuf::from("clip.mp4")));
    w.settle();
    assert!(w.app.boards.peek.as_ref().unwrap().editor.embeds.full.is_some(), "the fullscreen view is open");
    w.key(Key::Escape, Modifiers::NONE, "");
    let peek = w.app.boards.peek.as_ref().expect("the first Esc leaves the peek open");
    assert!(peek.editor.embeds.full.is_none(), "the first Esc closes the fullscreen view");
    w.key(Key::Escape, Modifiers::NONE, "");
    assert!(w.app.boards.peek.is_none(), "the second Esc closes the peek");
}
