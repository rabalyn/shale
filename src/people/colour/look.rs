//! What a link to a person looks like in the current theme (PPL-013): the text colour, and the two colours of a split underline.
//! Lifting a hue until it reads costs about twenty contrast sums, and the reading view draws every link in every frame, so the
//! answer is kept per colour and dropped when the theme changes.

use super::{Colour, Surface};
use crate::theme;
use eframe::egui::Color32;
use std::cell::RefCell;
use std::collections::HashMap;

/// A link to a person, drawn (PPL-013).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// the colour of the link text (the personal colour, else the group colour: PPL-010)
    pub text: Color32,
    /// the halves of the underline when the person has a group colour and a personal one: left the group, right the personal
    /// colour, with a soft blend; `None`: the underline is the text colour, as for every link
    pub split: Option<(Color32, Color32)>,
}

#[derive(Default)]
struct Cache {
    /// `theme::generation` the answers were made for
    theme: u64,
    looks: HashMap<Colour, Option<Look>>,
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
}

#[cfg(test)]
thread_local! {
    /// How many looks were made (not found in the cache), for the tests that count work (DEV-130).
    pub(super) static MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The look of a link to a person with this colour in the current theme; `None` for a person with no colour (the link is drawn as
/// any other).
pub fn look(colour: &Colour) -> Option<Look> {
    if colour.is_none() {
        return None;
    }
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        let generation = theme::generation();
        if c.theme != generation {
            c.looks.clear();
            c.theme = generation;
        }
        *c.looks.entry(*colour).or_insert_with(|| {
            #[cfg(test)]
            MADE.with(|m| m.set(m.get() + 1));
            let p = theme::palette();
            let text = colour.text(&p)?;
            let split = match colour.surface(&p) {
                Some(Surface::Split { left, right }) => Some((left, right)),
                _ => None,
            };
            Some(Look { text, split })
        })
    })
}
