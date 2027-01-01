//! The colours a person may choose for the hues of the kinds of cable (CFG-101), as plain data and text: the id of each group, the
//! generic colours by name, how a chosen colour is written, and which groups look alike. No settings, window or drawing is known here.

use super::cable_hues::{hue_places, lab, HueGroup, GROUPS, HUE_DEFAULTS};

/// The ids of the groups as they are written, in the order of [`GROUPS`].
const GROUP_IDS: [&str; 9] = ["picture", "extension", "network", "fibre", "audio", "control", "usb", "power", "other"];

/// The generic colours by name. The colour of the name at a place is the [`HUE_DEFAULTS`] at that place, so the default of the
/// group at a place is the name at that place.
pub const COLOUR_NAMES: [&str; 9] = ["red", "orange", "green", "cyan", "blue", "violet", "yellow", "brown", "grey"];

/// Two groups look alike when a shade of one and a shade of the other are closer than this in CIELAB (the measure of SHAPE-107).
/// The default colours stay well above it.
const ALIKE: f64 = 8.0;

/// A colour chosen for a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChosenHue {
    /// the generic colour at this place of [`COLOUR_NAMES`]
    Named(usize),
    Own([u8; 3]),
}

impl ChosenHue {
    /// A colour name or `#rrggbb`; none for anything else.
    pub fn read(text: &str) -> Option<ChosenHue> {
        match text.strip_prefix('#') {
            Some(hex) => read_hex(hex).map(ChosenHue::Own),
            None => COLOUR_NAMES.iter().position(|n| *n == text).map(ChosenHue::Named),
        }
    }

    /// As it is written.
    pub fn text(self) -> String {
        match self {
            ChosenHue::Named(place) => COLOUR_NAMES.get(place).copied().unwrap_or_default().to_string(),
            ChosenHue::Own([r, g, b]) => format!("#{r:02x}{g:02x}{b:02x}"),
        }
    }

    pub fn rgb(self) -> [u8; 3] {
        match self {
            ChosenHue::Named(place) => HUE_DEFAULTS.get(place).copied().unwrap_or_default(),
            ChosenHue::Own(rgb) => rgb,
        }
    }

    /// The colour of a group for which `text` is written; its default when there is none or it is not known.
    pub fn of(group: HueGroup, text: Option<&str>) -> ChosenHue {
        text.and_then(ChosenHue::read).unwrap_or(ChosenHue::default_of(group))
    }

    pub fn default_of(group: HueGroup) -> ChosenHue {
        ChosenHue::Named(group as usize)
    }
}

/// The six digits of `#rrggbb`, without the sign.
fn read_hex(hex: &str) -> Option<[u8; 3]> {
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    let [_, r, g, b] = n.to_be_bytes();
    Some([r, g, b])
}

impl HueGroup {
    /// How the group is written.
    pub fn id(self) -> &'static str {
        GROUP_IDS[self as usize]
    }
}

/// The base colour of every group, in the order of [`GROUPS`], from the texts written for them.
pub fn cable_bases<'a>(text_of: impl Fn(&str) -> Option<&'a str>) -> [[u8; 3]; 9] {
    GROUPS.map(|group| ChosenHue::of(group, text_of(group.id())).rgb())
}

fn close(a: [u8; 3], b: [u8; 3]) -> bool {
    let (a, b) = (lab(a), lab(b));
    a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f64>() < ALIKE * ALIKE
}

/// The pairs of groups that look alike on either canvas, in the order of [`GROUPS`]; `palette` is that of `cable_palette`.
pub fn alike_groups(palette: &[[[u8; 3]; 2]]) -> Vec<(HueGroup, HueGroup)> {
    let alike = |a: HueGroup, b: HueGroup| {
        let (one, other) = (&palette[hue_places(a)], &palette[hue_places(b)]);
        (0..2).any(|canvas| one.iter().any(|x| other.iter().any(|y| close(x[canvas], y[canvas]))))
    };
    let pairs = GROUPS.iter().enumerate().flat_map(|(i, a)| GROUPS[i + 1..].iter().map(move |b| (*a, *b)));
    pairs.filter(|(a, b)| alike(*a, *b)).collect()
}

#[cfg(test)]
#[path = "cable_choices_tests.rs"]
mod tests;
