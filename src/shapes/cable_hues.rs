//! One hue for each kind of wiring (SHAPE-107): which group a kind of port belongs to, the kind of a cable, and the shades of a hue,
//! worked out for both canvases from one base colour, whatever it is. Plain data: no file format, window or editor is known here.

use super::cable_colours::{DARK, LIGHT};
use std::ops::Range;

/// A group of kinds that share a hue, in the order of the table of base colours and of the legend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum HueGroup {
    Picture,
    Extension,
    Network,
    Fibre,
    Audio,
    Control,
    Usb,
    Power,
    Other,
}

pub const GROUPS: [HueGroup; 9] = [HueGroup::Picture, HueGroup::Extension, HueGroup::Network, HueGroup::Fibre, HueGroup::Audio, HueGroup::Control, HueGroup::Usb, HueGroup::Power, HueGroup::Other];

/// Every kind of port with its group.
pub const KIND_GROUPS: [(&str, HueGroup); 23] = [
    ("hdmi", HueGroup::Picture),
    ("displayport", HueGroup::Picture),
    ("dvi", HueGroup::Picture),
    ("vga", HueGroup::Picture),
    ("sdi", HueGroup::Picture),
    ("dtp", HueGroup::Extension),
    ("xtp", HueGroup::Extension),
    ("hdbaset", HueGroup::Extension),
    ("ethernet", HueGroup::Network),
    ("fibre-mm", HueGroup::Fibre),
    ("fibre-sm", HueGroup::Fibre),
    ("audio-analog", HueGroup::Audio),
    ("audio-digital", HueGroup::Audio),
    ("speaker", HueGroup::Audio),
    ("rs232", HueGroup::Control),
    ("ir", HueGroup::Control),
    ("relay", HueGroup::Control),
    ("contact", HueGroup::Control),
    ("dmx", HueGroup::Control),
    ("knx", HueGroup::Control),
    ("usb", HueGroup::Usb),
    ("power", HueGroup::Power),
    ("other", HueGroup::Other),
];

/// The base colour of each group, in the order of [`GROUPS`]: red, orange, green, cyan, blue, violet, yellow, brown, grey.
pub const HUE_DEFAULTS: [[u8; 3]; 9] = [[214, 40, 40], [240, 128, 16], [32, 160, 64], [16, 176, 192], [32, 96, 224], [160, 64, 208], [232, 200, 0], [122, 74, 42], [128, 128, 128]];

/// The shades of one hue.
pub const SHADES: usize = 4;
/// The places of the colours that are each cable's own, before the shades in the palette.
pub const OWN_PLACES: Range<usize> = 0..LIGHT.len();
/// How many colours the palette has.
pub const PLACES: usize = LIGHT.len() + GROUPS.len() * SHADES;

/// The places of the shades of a group.
pub fn hue_places(group: HueGroup) -> Range<usize> {
    let first = OWN_PLACES.end + group as usize * SHADES;
    first..first + SHADES
}

/// The group of the shade at `place`; none for a colour of a cable's own.
pub fn group_at(place: usize) -> Option<HueGroup> {
    GROUPS.get(place.checked_sub(OWN_PLACES.end)? / SHADES).copied()
}

fn group_of(kind: &str) -> HueGroup {
    KIND_GROUPS.iter().find(|(k, _)| *k == kind).map_or(HueGroup::Other, |(_, g)| *g)
}

fn place_of(kind: &str) -> usize {
    KIND_GROUPS.iter().position(|(k, _)| *k == kind).unwrap_or(KIND_GROUPS.len())
}

/// The group of a cable from the kinds of the ports at its ends (the kind first, then the further modes), none for an end that is on
/// no port: the kind both name, else the one they have in common that stands earliest at both; without one, the group that a kind of
/// each belongs to (HDMI and DVI are picture signals), again the earliest at both; else grey. With one port, its kind. Which end is
/// which changes nothing.
pub fn cable_group(ends: [Option<&[String]>; 2]) -> HueGroup {
    match ends {
        [Some(a), Some(b)] => {
            let common = a.iter().enumerate().filter_map(|(i, k)| b.iter().position(|o| o == k).map(|j| (i + j, place_of(k), k)));
            common.min().map_or_else(|| common_group(a, b), |(_, _, k)| group_of(k))
        }
        [Some(a), None] | [None, Some(a)] => a.first().map_or(HueGroup::Other, |k| group_of(k)),
        [None, None] => HueGroup::Other,
    }
}

/// The group, never grey, that a kind of each port belongs to: of several the one earliest at both, then the first of the table.
fn common_group(a: &[String], b: &[String]) -> HueGroup {
    let at_b = |group| b.iter().position(|k| group_of(k) == group);
    let shared = a.iter().enumerate().filter_map(|(i, k)| {
        let group = group_of(k);
        at_b(group).filter(|_| group != HueGroup::Other).map(|j| (i + j, group as usize, group))
    });
    shared.min_by_key(|(at, row, _)| (*at, *row)).map_or(HueGroup::Other, |(_, _, group)| group)
}

fn linear(c: u8) -> f64 {
    let c = f64::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// CIELAB of an sRGB colour.
pub(super) fn lab(c: [u8; 3]) -> [f64; 3] {
    let [r, g, b] = c.map(linear);
    let f = |t: f64| if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
    let x = f((0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047);
    let y = f(0.2126 * r + 0.7152 * g + 0.0722 * b);
    let z = f((0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883);
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

/// The sRGB colour of a CIELAB one; none outside of what a screen shows.
fn srgb([l, a, b]: [f64; 3]) -> Option<[u8; 3]> {
    let fy = (l + 16.0) / 116.0;
    let back = |t: f64| if t * t * t > 0.008856 { t * t * t } else { (t - 16.0 / 116.0) / 7.787 };
    let (x, y, z) = (0.95047 * back(fy + a / 500.0), back(fy), 1.08883 * back(fy - b / 200.0));
    let rows = [[3.2406, -1.5372, -0.4986], [-0.9689, 1.8758, 0.0415], [0.0557, -0.2040, 1.0570]];
    let mut out = [0; 3];
    for (channel, row) in out.iter_mut().zip(rows) {
        let v: f64 = row[0] * x + row[1] * y + row[2] * z;
        if !(-0.0005..=1.0005).contains(&v) {
            return None;
        }
        let v = v.clamp(0.0, 1.0);
        let v = if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        *channel = (v * 255.0).round() as u8;
    }
    Some(out)
}

/// The shades of the hue of `base` on one canvas, darkest first. The hue stays; the lightnesses lie where every shade has 3:1 to the
/// canvas, a light base a little higher than a dark one, and the strength is at least what tells a hue apart. A grey base (black
/// and white too) gives greys.
pub fn hue_shades(base: [u8; 3], dark: bool) -> [[u8; 3]; SHADES] {
    let [l, a, b] = lab(base);
    let strength = a.hypot(b);
    let strength = if strength < 5.0 { 0.0 } else { strength.max(30.0) };
    let hue = b.atan2(a);
    let (low, high, step) = if dark { (46.0, 92.0, 12.0) } else { (16.0, 60.0, 10.0) };
    let slack = high - low - step * (SHADES - 1) as f64;
    let start = low + slack * ((l - 30.0) / 40.0).clamp(0.0, 1.0);
    std::array::from_fn(|shade| {
        let l = start + step * shade as f64;
        // as strong as a screen shows it at this lightness; without any strength it is a grey, which it always shows
        let shown = (0..=20).rev().find_map(|k| {
            let c = strength * f64::from(k) / 20.0;
            srgb([l, c * hue.cos(), c * hue.sin()])
        });
        shown.unwrap_or_default()
    })
}

#[cfg(test)]
thread_local! {
    static PALETTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How often this thread has worked out a palette (tests count the work).
#[cfg(test)]
pub fn palettes_made() -> usize {
    PALETTES.with(std::cell::Cell::get)
}

/// Every colour of a cable by its place, as `[on a light canvas, on a dark one]`: each cable's own first, then the shades of the base
/// colours of the groups.
pub fn cable_palette(bases: &[[u8; 3]; 9]) -> Vec<[[u8; 3]; 2]> {
    #[cfg(test)]
    PALETTES.with(|n| n.set(n.get() + 1));
    let own = LIGHT.iter().zip(DARK).map(|(light, dark)| [*light, dark]);
    let hues = bases.iter().flat_map(|base| {
        let (light, dark) = (hue_shades(*base, false), hue_shades(*base, true));
        (0..SHADES).map(move |i| [light[i], dark[i]])
    });
    own.chain(hues).collect()
}

#[cfg(test)]
#[path = "cable_hues_tests.rs"]
mod tests;
