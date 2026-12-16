//! The palette of the type colours in every colour scheme, and the colours a person chose (LINK-062, LINK-063, LINK-064).

use super::colours::{chosen, scheme_colours, set_chosen, TypeColour, MAX_CHOSEN, MIN_CONTRAST};
use super::{Registry, OTHER};
use crate::theme::Palette;
use crate::themes::{contrast, Themes};
use eframe::egui::Color32;
use shale_source_protocol::NoteTypeDecl;

/// Every colour scheme: Shale's and the built-in ones, dark and light.
fn schemes() -> Vec<(String, Palette)> {
    let all: Vec<(String, Palette)> = Themes::load(None).list.into_iter().map(|t| (t.name, t.palette)).collect();
    assert!(all.len() >= 9, "Shale and the eight built-in themes");
    assert!(all.iter().any(|(_, p)| p.dark) && all.iter().any(|(_, p)| !p.dark), "dark and light ones");
    all
}

fn linear(v: u8) -> f64 {
    let v = f64::from(v) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// How the colour looks to a person with protanopia, deuteranopia or tritanopia (the matrices of Machado, Oliveira and Fernandes, 2009,
/// severity 1.0, on linear RGB), as linear RGB.
fn simulate(c: Color32, m: [[f64; 3]; 3]) -> [f64; 3] {
    let l = [linear(c.r()), linear(c.g()), linear(c.b())];
    [0, 1, 2].map(|i| (m[i][0] * l[0] + m[i][1] * l[1] + m[i][2] * l[2]).clamp(0.0, 1.0))
}

const PROTAN: [[f64; 3]; 3] = [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]];
const DEUTAN: [[f64; 3]; 3] = [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.011820, 0.042940, 0.968881]];
const TRITAN: [[f64; 3]; 3] = [[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.303900]];
const IDENTITY: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// CIE L*a*b* of a linear RGB colour (D65).
fn lab(l: [f64; 3]) -> [f64; 3] {
    let x = 0.4124 * l[0] + 0.3576 * l[1] + 0.1805 * l[2];
    let y = 0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2];
    let z = 0.0193 * l[0] + 0.1192 * l[1] + 0.9505 * l[2];
    let f = |t: f64| if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
    let (fx, fy, fz) = (f(x / 0.95047), f(y), f(z / 1.08883));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// The distance of two colours as a person with this sight sees them (CIE76 delta E: 2.3 is just noticeable, 10 and more is a plain difference).
fn distance(a: Color32, b: Color32, sight: [[f64; 3]; 3]) -> f64 {
    let (a, b) = (lab(simulate(a, sight)), lab(simulate(b, sight)));
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn least_distance(colours: &[Color32], sight: [[f64; 3]; 3]) -> f64 {
    let mut least = f64::MAX;
    for (i, a) in colours.iter().enumerate() {
        for b in &colours[i + 1..] {
            least = least.min(distance(*a, *b, sight));
        }
    }
    least
}

// spec: LINK-063
#[test]
fn link_063_every_type_colour_reads_against_the_background_in_every_scheme() {
    for (name, p) in schemes() {
        for (slot, colour) in scheme_colours(&p).iter().enumerate() {
            for (ground, bg) in [("window", p.bg_primary), ("panel", p.bg_secondary)] {
                let c = contrast(*colour, bg);
                assert!(c >= MIN_CONTRAST, "{name}: slot {slot} {colour:?} has contrast {c:.2} on the {ground}");
            }
        }
    }
}

// spec: LINK-063
#[test]
fn link_063_a_dark_and_a_light_scheme_have_their_own_hues() {
    let (dark, light) = (scheme_colours(&Palette::shale()), scheme_colours(&schemes().into_iter().map(|s| s.1).find(|p| !p.dark).unwrap()));
    assert_ne!(dark, light);
    let lum = |c: &Color32| u32::from(c.r()) + u32::from(c.g()) + u32::from(c.b());
    assert!(dark.iter().map(lum).sum::<u32>() > light.iter().map(lum).sum::<u32>(), "the colours for a dark scheme are the lighter ones");
}

// spec: LINK-063
#[test]
fn link_063_the_ten_colours_are_told_apart_and_the_first_eight_under_colour_blindness_too() {
    for (name, p) in schemes() {
        let colours = scheme_colours(&p);
        let normal = least_distance(&colours, IDENTITY);
        assert!(normal >= 15.0, "{name}: two of the ten colours are only {normal:.1} apart");
        for (sight, what) in [(PROTAN, "protanopia"), (DEUTAN, "deuteranopia"), (TRITAN, "tritanopia")] {
            let least = least_distance(&colours[..8], sight);
            assert!(least >= 6.0, "{name}: two of the first eight colours are only {least:.1} apart with {what}");
        }
    }
}

fn tickets() -> Vec<NoteTypeDecl> {
    vec![NoteTypeDecl { id: "ticket".into(), name: "Tickets".into(), value: "zammad-ticket".into(), colour: "green".into() }]
}

// spec: LINK-064
#[test]
fn link_064_a_type_has_the_colour_of_its_slot_a_chosen_colour_wins_and_a_reset_brings_the_slot_back() {
    let p = Palette::shale();
    let r = Registry::new(&[]);
    let scheme = scheme_colours(&p);
    assert_eq!(r.colour("person", &[], &p), scheme[1]);
    assert_eq!(r.colour("note", &[], &p), scheme[7]);
    let mut list = Vec::new();
    assert!(set_chosen(&mut list, "person", Some([1, 2, 3])));
    assert_eq!(chosen(&list, "person"), Some([1, 2, 3]));
    assert_eq!(r.colour("person", &list, &p), Color32::from_rgb(1, 2, 3), "what the person chose wins over the scheme");
    assert_eq!(r.colour("note", &list, &p), scheme[7], "the others stay");
    assert!(!set_chosen(&mut list, "person", Some([1, 2, 3])), "the same colour again changes nothing");
    assert!(set_chosen(&mut list, "person", Some([9, 9, 9])));
    assert_eq!(list.len(), 1, "one row for a type");
    assert!(set_chosen(&mut list, "person", None), "reset");
    assert!(list.is_empty());
    assert_eq!(r.colour("person", &list, &p), scheme[1]);
    assert!(!set_chosen(&mut list, "person", None), "resetting what is not chosen changes nothing");
    assert!(!set_chosen(&mut list, "", Some([1, 1, 1])), "no id, no type");
    for i in 0..MAX_CHOSEN + 10 {
        set_chosen(&mut list, &format!("t{i}"), Some([1, 1, 1]));
    }
    assert_eq!(list.len(), MAX_CHOSEN, "a list of the file cannot grow without end");
}

// spec: LINK-064
#[test]
fn link_064_the_chosen_colour_of_a_type_of_an_add_on_that_is_off_is_kept_for_when_it_comes_back() {
    let p = Palette::shale();
    let decls = tickets();
    let mut list = vec![TypeColour { id: "zammad/ticket".into(), colour: [10, 20, 30] }];
    let on = Registry::new(&[("zammad", decls.as_slice())]);
    assert_eq!(on.colour("zammad/ticket", &list, &p), Color32::from_rgb(10, 20, 30));
    assert_eq!(on.colours(&list, &p)["zammad/ticket"], Color32::from_rgb(10, 20, 30));
    let off = Registry::new(&[]);
    assert_eq!(off.colour("zammad/ticket", &list, &p), off.colour(OTHER, &list, &p), "off: the colour of Other");
    assert!(!off.colours(&list, &p).contains_key("zammad/ticket"), "not listed");
    assert_eq!(chosen(&list, "zammad/ticket"), Some([10, 20, 30]), "but the choice is kept");
    set_chosen(&mut list, "person", Some([5, 5, 5]));
    assert_eq!(chosen(&list, "zammad/ticket"), Some([10, 20, 30]), "another choice does not drop it");
    assert_eq!(on.colour("zammad/ticket", &list, &p), Color32::from_rgb(10, 20, 30), "back on: the same colour");
}

// spec: LINK-062
#[test]
fn link_062_an_add_on_type_asks_for_a_slot_of_the_scheme_and_follows_the_scheme() {
    let decls = tickets();
    let r = Registry::new(&[("zammad", decls.as_slice())]);
    for (_, p) in schemes() {
        assert_eq!(r.colour("zammad/ticket", &[], &p), scheme_colours(&p)[2], "the slot green, in this scheme's own green");
        assert_eq!(r.slot_colour("zammad/ticket", &p), scheme_colours(&p)[2]);
    }
}
