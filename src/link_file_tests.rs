//! The tests of what a download is made of before any byte moves.

use super::*;
use std::path::Path;

fn choice(size: Size, location: Location) -> Choice {
    Choice { size, location }
}

// spec: EXT-449
#[test]
fn ext_449_the_settings_are_the_start_and_an_unknown_word_is_the_default() {
    assert_eq!(start_choice(Some("1024"), Some("keep")), choice(Size::Px1024, Location::Keep));
    assert_eq!(start_choice(Some("original"), None), choice(Size::Original, Location::Remove));
    assert_eq!(start_choice(Some("999"), Some("maybe")), Choice::default());
    assert_eq!(start_choice(None, None), choice(Size::Px2048, Location::Remove));
}

// spec: EXT-450
#[test]
fn ext_450_the_keys_go_through_every_size_and_both_locations() {
    let mut size = Size::Original;
    for _ in 0..Size::ALL.len() {
        size = next_size(size);
    }
    assert_eq!(size, Size::Original);
    assert_eq!(next_size(Size::Px4096), Size::Original);
    assert_eq!(other_location(other_location(Location::Keep)), Location::Keep);
}

// spec: EXT-452
#[test]
fn ext_452_heic_and_raw_are_said_before_the_pick() {
    for name in ["IMG_1.HEIC", "a.heif", "b.dng", "c.cr3", "d.avif"] {
        assert_eq!(outlook(name, choice(Size::Original, Location::Keep)), Outlook::Plain, "{name}");
        assert_eq!(outlook(name, choice(Size::Px2048, Location::Remove)), Outlook::ServerPicture(2048), "{name}");
        assert!(matches!(outlook(name, choice(Size::Original, Location::Remove)), Outlook::Refused(Refusal::CannotOpen(_))), "{name}");
        assert!(matches!(outlook(name, choice(Size::Px1024, Location::Keep)), Outlook::Refused(_)), "{name}");
    }
    for c in [choice(Size::Original, Location::Remove), choice(Size::Px4096, Location::Keep)] {
        assert_eq!(outlook("holiday.jpg", c), Outlook::Plain);
        assert_eq!(outlook("no ending", c), Outlook::Plain);
    }
    assert_eq!(outlook("a.gif", choice(Size::Px1024, Location::Remove)), Outlook::Plain);
    assert_eq!(outlook("a.gif", choice(Size::Px1024, Location::Keep)), Outlook::Refused(Refusal::CannotKeep));
}

// spec: EXT-452
#[test]
fn ext_452_the_english_words_of_a_refusal_are_those_of_the_picture_maker() {
    for why in [Refusal::Unknown, Refusal::CannotOpen(Format::Heic), Refusal::Animated, Refusal::TooLarge, Refusal::Broken, Refusal::CannotKeep, Refusal::ServerPicture, Refusal::NotCertain] {
        assert_eq!(refusal_words(why), why.to_string(), "{why:?}");
    }
}

// spec: EXT-441, IMM-009
#[test]
fn ext_441_the_content_names_the_ending_and_anything_else_has_none() {
    assert_eq!(ending_of(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("jpg"));
    assert_eq!(ending_of(b"\0\0\0\x18ftypheic\0\0\0\0"), Some("heic"));
    assert_eq!(ending_of(b"\0\0\0\x18ftypcrx \0\0\0\0"), Some("cr3"));
    assert_eq!(ending_of(b"FUJIFILMCCD-RAW 0201"), Some("raf"));
    for other in [&b"<!DOCTYPE html><html></html>"[..], b"#!/bin/sh\n", b"%PDF-1.7", b"MZ\x90\0", b""] {
        assert_eq!(ending_of(other), None, "{other:?}");
    }
}

// spec: EXT-441, IMM-009
#[test]
fn ext_441_the_name_is_safe_everywhere_and_never_has_the_claimed_ending() {
    assert_eq!(file_name("IMG_0001.HEIC", "x", "jpg"), "IMG_0001.jpg");
    assert_eq!(file_name("", "Sunset [1] #2.jpg", "jpg"), "Sunset -1- -2.jpg");
    assert_eq!(file_name("", "", "png"), "picture.png");
    assert_eq!(file_name("...", "a: b?.png", "png"), "a- b-.png");
    assert_eq!(file_name("note.md.jpg", "", "jpg"), "note.md.txt.jpg");
    for hostile in ["../../etc/passwd", "a/b\\c.png", "CON", "x.", " . "] {
        let name = file_name(hostile, "t", "jpg");
        assert_eq!(Path::new(&name).components().count(), 1, "{hostile:?} gave {name:?}");
        assert!(name.ends_with(".jpg") && !name.starts_with('.') && !name.contains(['/', '\\', ':']), "{name:?}");
    }
    let long = file_name(&"ä".repeat(300), "", "jpg");
    assert!(long.len() <= crate::fsutil::MADE_NAME_MAX, "{}", long.len());
}
