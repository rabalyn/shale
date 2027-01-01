//! The hues of the kinds of wiring (SHAPE-107): the groups, the kind of a cable, the shades from any base colour, and which hues stay
//! hard to tell apart.

use super::*;
use crate::shapes::fit::KINDS;

fn kinds(list: &[&str]) -> Vec<String> {
    list.iter().map(|k| k.to_string()).collect()
}

// spec: SHAPE-107
#[test]
fn shape_107_every_kind_of_port_is_in_one_group() {
    for kind in KINDS {
        assert_eq!(KIND_GROUPS.iter().filter(|(k, _)| *k == kind).count(), 1, "{kind}");
    }
    assert_eq!(KIND_GROUPS.len(), KINDS.len());
}

// spec: SHAPE-107
#[test]
fn shape_107_the_kind_of_a_cable_comes_from_the_ports_at_its_ends() {
    let (hdmi, dtp, usb) = (kinds(&["hdmi"]), kinds(&["dtp", "hdbaset"]), kinds(&["usb"]));
    let many = kinds(&["ethernet", "hdbaset", "dtp"]);
    let of = |a: Option<&Vec<String>>, b: Option<&Vec<String>>| cable_group([a.map(Vec::as_slice), b.map(Vec::as_slice)]);
    assert_eq!(of(Some(&hdmi), Some(&hdmi)), HueGroup::Picture);
    assert_eq!(of(Some(&dtp), Some(&many)), HueGroup::Extension, "a kind in common");
    assert_eq!(of(Some(&many), Some(&dtp)), of(Some(&dtp), Some(&many)), "whichever end is first");
    assert_eq!(of(Some(&hdmi), Some(&usb)), HueGroup::Other);
    assert_eq!(of(Some(&hdmi), Some(&kinds(&["dvi"]))), HueGroup::Picture, "a group in common");
    // a kind both name goes before a group they merely share, even one that stands earlier
    assert_eq!(of(Some(&kinds(&["hdmi", "usb"])), Some(&kinds(&["dvi", "usb"]))), HueGroup::Usb);
    assert_eq!(of(Some(&kinds(&["first-new"])), Some(&kinds(&["other-new"]))), HueGroup::Other);
    // two groups in common: the earliest at both, at a tie the first of the table, whichever end is first
    let pairs = [(kinds(&["sdi", "audio-analog"]), kinds(&["audio-digital", "dvi"]), HueGroup::Picture), (kinds(&["audio-analog", "hdmi"]), kinds(&["audio-digital", "rs232", "dvi"]), HueGroup::Audio)];
    for (a, b, group) in pairs {
        assert_eq!((of(Some(&a), Some(&b)), of(Some(&b), Some(&a))), (group, group), "{a:?} {b:?}");
    }
    assert_eq!((of(Some(&usb), None), of(None, Some(&usb)), of(None, None)), (HueGroup::Usb, HueGroup::Usb, HueGroup::Other));
    assert_eq!(of(Some(&kinds(&["new-thing"])), None), HueGroup::Other);
}

fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let luminance = |c: [u8; 3]| 0.2126 * linear(c[0]) + 0.7152 * linear(c[1]) + 0.0722 * linear(c[2]);
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The canvas colours of the editor.
const CANVAS: [(bool, [u8; 3]); 2] = [(false, [255, 255, 255]), (true, [18, 18, 18])];

// spec: SHAPE-107
#[test]
fn shape_107_any_base_colour_gives_shades_that_are_seen_and_differ() {
    let odd = [[0, 0, 0], [255, 255, 255], [128, 128, 128], [255, 224, 232], [20, 0, 40], [255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0]];
    for base in odd.into_iter().chain(HUE_DEFAULTS) {
        for (dark, canvas) in CANVAS {
            let shades = hue_shades(base, dark);
            assert_eq!(shades, hue_shades(base, dark), "the same everywhere");
            for (i, a) in shades.iter().enumerate() {
                assert!(contrast(*a, canvas) >= 3.0, "{base:?} {a:?} on {canvas:?}");
                for b in &shades[i + 1..] {
                    assert!(distance(lab(*a), lab(*b)) >= 8.0, "{base:?} {a:?} {b:?}");
                }
                if base[0] == base[1] && base[1] == base[2] {
                    assert!(a.iter().max().unwrap() - a.iter().min().unwrap() <= 1, "grey stays grey: {a:?}");
                }
            }
        }
    }
    let same = cable_palette(&[[10, 120, 200]; 9]);
    assert_eq!(same.len(), PLACES);
    assert_eq!(same[hue_places(HueGroup::Picture)], same[hue_places(HueGroup::Power)], "two groups with one base look alike");
}

/// Full colour blindness as a matrix on linear light (Machado, Oliveira and Fernandes 2009): protan, deutan, tritan.
const BLIND: [[[f64; 3]; 3]; 3] = [
    [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]],
    [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.011820, 0.042940, 0.968881]],
    [[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.303900]],
];

/// The colour in CIELAB as it is seen with `blind`.
fn seen(c: [u8; 3], blind: &[[f64; 3]; 3]) -> [f64; 3] {
    let v = c.map(linear);
    let [r, g, b] = blind.map(|row| (row[0] * v[0] + row[1] * v[1] + row[2] * v[2]).clamp(0.0, 1.0));
    let f = |t: f64| if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
    let x = f((0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047);
    let y = f(0.2126 * r + 0.7152 * g + 0.0722 * b);
    let z = f((0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883);
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

// spec: SHAPE-107
#[test]
fn shape_107_the_hues_that_stay_hard_to_tell_apart_are_the_ones_written_down() {
    use HueGroup::*;
    let close = |a: [u8; 3], b: [u8; 3]| BLIND.iter().any(|m| distance(seen(a, m), seen(b, m)) < 8.0);
    let mut hard = Vec::new();
    for (i, a) in GROUPS.iter().enumerate() {
        for b in &GROUPS[i + 1..] {
            let pair = |dark| {
                let (one, other) = (hue_shades(HUE_DEFAULTS[*a as usize], dark), hue_shades(HUE_DEFAULTS[*b as usize], dark));
                one.iter().any(|x| other.iter().any(|y| close(*x, *y)))
            };
            if pair(false) || pair(true) {
                hard.push((*a, *b));
            }
        }
    }
    let written = [
        (Picture, Extension),
        (Picture, Network),
        (Picture, Usb),
        (Picture, Power),
        (Extension, Network),
        (Extension, Control),
        (Extension, Usb),
        (Extension, Power),
        (Network, Fibre),
        (Network, Usb),
        (Network, Power),
        (Fibre, Audio),
        (Fibre, Control),
        (Audio, Control),
        (Audio, Other),
        (Usb, Power),
    ];
    assert_eq!(hard, written);
}
