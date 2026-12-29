//! XWIKI-094, XWIKI-100: the colours and letters come from the theme.

use super::look::look;
use super::marks::Mark;
use crate::theme::Palette;

// spec: XWIKI-094, XWIKI-100
#[test]
fn xwiki_100_each_mark_has_its_letter_and_a_tint_of_the_palette_so_the_colour_is_not_the_only_sign() {
    let p = Palette::shale();
    assert!(p.dark, "the built-in dark theme");
    let n = look(&p, Mark::New);
    let m = look(&p, Mark::Changed);
    let d = look(&p, Mark::Gone);
    let bang = look(&p, Mark::Refused);
    let grey = look(&p, Mark::Grey);
    assert_eq!((n.letter, m.letter, d.letter, bang.letter, grey.letter), ("N", "M", "D", "!", ""));
    assert_eq!((n.tint, n.ink), (Some(p.good_bg), p.good), "green");
    assert_eq!((m.tint, m.ink), (Some(p.warn_bg), p.warn), "yellow");
    assert_eq!((d.tint, d.ink), (Some(p.bad_bg), p.link_missing), "red");
    assert_eq!((bang.tint, bang.ink), (d.tint, d.ink), "D and ! are both red, told apart by the letter");
    assert_eq!((grey.tint, grey.ink, grey.dim), (None, p.faint, true), "grey is dimmed, not tinted");
    assert!(!n.dim && !m.dim && !d.dim && !bang.dim);
    // the three tints differ from one another and from the surface of the list, in the dark theme
    let tints = [p.good_bg, p.warn_bg, p.bad_bg];
    assert!(tints.iter().all(|t| *t != p.bg_primary && *t != p.bg_secondary));
    assert!(tints[0] != tints[1] && tints[1] != tints[2] && tints[0] != tints[2]);
}

// spec: XWIKI-100
#[test]
fn xwiki_100_a_change_of_the_theme_changes_the_tints() {
    let dark = Palette::shale();
    let mut light = dark;
    light.good_bg = eframe::egui::Color32::from_rgb(220, 245, 225);
    assert_ne!(look(&dark, Mark::New).tint, look(&light, Mark::New).tint, "the tint is read from the palette handed in, not a fixed colour");
}
