//! The colours of the note types (LINK-062, LINK-063, LINK-064, #1132). A colour scheme has a palette of ten **slots** for them, worked out from
//! the colours of the scheme: a type asks for a slot (never a fixed colour) and gets a colour that reads on the scheme's background. A colour the
//! person chose wins over the slot and can be reset. The chosen colours are kept **on this computer** with the theme (the settings file, not the
//! vault): the colour that reads on a dark theme is not the one for a light one, and the vault may be shared. They stay when the add-on of a type
//! is off or removed, for when it comes back.

use super::{Registry, OTHER};
use crate::theme::Palette;
use crate::themes::lift_all;
use eframe::egui::Color32;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// The lowest contrast of a type colour against the background of the window and of the side panels: a part of the interface (WCAG 2, 1.4.11).
pub const MIN_CONTRAST: f32 = 3.0;
/// The most colours a person may have chosen.
pub const MAX_CHOSEN: usize = 256;

const fn c(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// The hues of the slots for a dark scheme, then for a light one (darker, so they read on white). The first eight follow the Okabe and Ito set
/// for colour blindness (blue, orange, bluish green, yellow, sky blue, vermilion, reddish purple, and a grey) and are told apart under
/// protanopia, deuteranopia and tritanopia (`colour_tests`); brown and lilac are told apart by people with full colour vision only.
const DARK: [Color32; 10] = [c(61, 133, 229), c(243, 136, 3), c(8, 184, 100), c(253, 255, 39), c(104, 228, 255), c(239, 79, 58), c(191, 108, 180), c(160, 160, 160), c(191, 127, 91), c(167, 122, 255)];
const LIGHT: [Color32; 10] = [c(17, 82, 173), c(213, 93, 0), c(27, 123, 70), c(129, 142, 28), c(0, 141, 187), c(174, 46, 1), c(185, 81, 149), c(100, 100, 100), c(139, 65, 33), c(134, 89, 190)];

/// The ten colours of the slots in the colour scheme `p`: the hues of its kind (dark or light), each moved towards the text's extreme until it
/// has [`MIN_CONTRAST`] against the window's background and the side panels', so it reads in every scheme, a theme file's included.
pub fn scheme_colours(p: &Palette) -> [Color32; 10] {
    let (base, extreme) = if p.dark { (&DARK, Color32::WHITE) } else { (&LIGHT, Color32::BLACK) };
    let grounds = [p.bg_primary, p.bg_secondary];
    base.map(|colour| lift_all(colour, &grounds, extreme, MIN_CONTRAST))
}

/// A colour the person chose for a type of the registry, as `[red, green, blue]`: one row of the `note_type_colours` of the settings file.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TypeColour {
    /// The id of the type (`person`, `zammad/ticket`).
    pub id: String,
    pub colour: [u8; 3],
}

/// The colour the person chose for the type `id`, if any.
pub fn chosen(list: &[TypeColour], id: &str) -> Option<[u8; 3]> {
    list.iter().find(|t| t.id == id).map(|t| t.colour)
}

/// Choose a colour for the type `id`, or (`None`) reset it to the colour of the scheme. Returns whether the list changed. A list never has more
/// than [`MAX_CHOSEN`] rows and an empty id is no type.
pub fn set_chosen(list: &mut Vec<TypeColour>, id: &str, colour: Option<[u8; 3]>) -> bool {
    if id.is_empty() {
        return false;
    }
    match (list.iter().position(|t| t.id == id), colour) {
        (Some(at), Some(colour)) => std::mem::replace(&mut list[at].colour, colour) != colour,
        (Some(at), None) => {
            list.remove(at);
            true
        }
        (None, Some(colour)) if list.len() < MAX_CHOSEN => {
            list.push(TypeColour { id: id.to_string(), colour });
            true
        }
        (None, _) => false,
    }
}

impl Registry {
    /// The colour of the type `id` in the scheme `p`: the one the person chose, else the one of its slot. An id the registry does not have (a type
    /// of an add-on that is off or removed) has the colour of **Other**. A caller may paint over it (the colour of a person, PPL-018).
    pub fn colour(&self, id: &str, chosen_list: &[TypeColour], p: &Palette) -> Color32 {
        let Some(t) = self.get(id) else { return self.colour(OTHER, chosen_list, p) };
        chosen(chosen_list, &t.id).map_or_else(|| scheme_colours(p)[t.slot], |[r, g, b]| Color32::from_rgb(r, g, b))
    }

    /// The colour of every type of the registry, by id: what a graph asks for once when it is built, and again when the theme or the choice
    /// changes (never per frame). The colour of **Other** is under [`OTHER`] and is the one of an id that is not in the map.
    pub fn colours(&self, chosen_list: &[TypeColour], p: &Palette) -> HashMap<String, Color32> {
        let scheme = scheme_colours(p);
        self.list().iter().map(|t| (t.id.clone(), chosen(chosen_list, &t.id).map_or(scheme[t.slot], |[r, g, b]| Color32::from_rgb(r, g, b)))).collect()
    }

    /// The colour of the slot of the type `id`, ignoring what the person chose.
    pub fn slot_colour(&self, id: &str, p: &Palette) -> Color32 {
        scheme_colours(p)[self.get(id).map_or(super::OTHER_SLOT, |t| t.slot)]
    }
}
