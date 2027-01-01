//! The colours a person may choose (CFG-101): how they are written and read, the bases they give and which look alike.

use super::*;
use crate::shapes::cable_palette;

// spec: CFG-101
#[test]
fn cfg_101_a_name_or_a_hex_colour_is_read_and_anything_else_is_the_default() {
    for (place, name) in COLOUR_NAMES.iter().enumerate() {
        let chosen = ChosenHue::read(name).unwrap();
        assert_eq!((chosen, chosen.rgb(), chosen.text()), (ChosenHue::Named(place), HUE_DEFAULTS[place], (*name).to_string()));
    }
    assert_eq!(ChosenHue::read("#0aFf10"), Some(ChosenHue::Own([10, 255, 16])));
    assert_eq!(ChosenHue::Own([10, 255, 16]).text(), "#0aff10");
    for odd in ["", "Red", "pink", "#", "#fff", "#12345", "#1234567", "#12345g", "#+12345", "123456", " red"] {
        assert_eq!(ChosenHue::of(HueGroup::Usb, Some(odd)), ChosenHue::default_of(HueGroup::Usb), "{odd:?}");
    }
}

// spec: CFG-101
#[test]
fn cfg_101_the_texts_of_the_groups_give_the_nine_bases() {
    assert_eq!(cable_bases(|_| None), HUE_DEFAULTS);
    let bases = cable_bases(|id| match id {
        "network" => Some("#010203"),
        "power" => Some("blue"),
        "usb" => Some("unknown"),
        _ => None,
    });
    let mut want = HUE_DEFAULTS;
    (want[HueGroup::Network as usize], want[HueGroup::Power as usize]) = ([1, 2, 3], HUE_DEFAULTS[4]);
    assert_eq!(bases, want);
    for (group, id) in GROUPS.iter().zip(GROUP_IDS) {
        assert_eq!(group.id(), id);
    }
}

// spec: CFG-101
#[test]
fn cfg_101_two_equal_colours_look_alike_and_the_defaults_do_not() {
    assert_eq!(alike_groups(&cable_palette(&HUE_DEFAULTS)), []);
    let mut bases = HUE_DEFAULTS;
    bases[HueGroup::Network as usize] = bases[HueGroup::Picture as usize];
    assert_eq!(alike_groups(&cable_palette(&bases)), [(HueGroup::Picture, HueGroup::Network)]);
}
