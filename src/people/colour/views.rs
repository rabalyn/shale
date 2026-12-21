//! What the views of mail, the properties card and the chat ask of the person colours (PPL-014, PPL-015, PPL-016): the colour of a
//! person by what the view has (a name and an address, a list of addresses, a Matrix id), and the lifted colours of it cached, because a
//! mail list draws hundreds of rows a frame and lifting a hue costs a few contrast sums.
//!
//! The lookups are maps ([`super::of_email`], [`super::of_matrix`], [`super::of_name`]); nothing here scans the vault.

use super::{generation, of_email, of_matrix, of_name, Colour, Hue, Surface};
use crate::theme;
use eframe::egui::Color32;
use std::cell::RefCell;
use std::collections::HashMap;

/// What identifies a [`Colour`] in the cache.
type Key = (Option<Hue>, Option<Hue>, Option<Hue>);

#[derive(Default)]
struct Cache {
    /// `(theme::generation(), generation())` the entries were made under
    at: (u64, u64),
    text: HashMap<Key, Option<Color32>>,
    surface: HashMap<Key, Option<Surface>>,
    /// how many colours were lifted, for the tests that count work (DEV-130)
    #[cfg(test)]
    lifts: usize,
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
}

fn text_map(c: &mut Cache) -> &mut HashMap<Key, Option<Color32>> {
    &mut c.text
}

fn surface_map(c: &mut Cache) -> &mut HashMap<Key, Option<Surface>> {
    &mut c.surface
}

fn key(c: &Colour) -> Key {
    (c.own, c.group, c.auto)
}

fn cached<T: Copy>(c: &Colour, pick: fn(&mut Cache) -> &mut HashMap<Key, T>, lift: impl FnOnce(&Colour) -> T) -> T {
    CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        let now = (theme::generation(), generation());
        if cache.at != now {
            cache.at = now;
            cache.text.clear();
            cache.surface.clear();
        }
        if let Some(v) = pick(&mut cache).get(&key(c)) {
            return *v;
        }
        let v = lift(c);
        #[cfg(test)]
        {
            cache.lifts += 1;
        }
        pick(&mut cache).insert(key(c), v);
        v
    })
}

/// The text colour of `c` in the current theme (4.5:1), `None` for a person with no colour. Cached per theme and snapshot.
pub fn text(c: &Colour) -> Option<Color32> {
    if c.is_none() {
        return None;
    }
    cached(c, text_map, |c| c.text(&theme::palette()))
}

/// The surface colour of `c` in the current theme (a dot, 3:1): one colour or a split. Cached per theme and snapshot.
pub fn surface(c: &Colour) -> Option<Surface> {
    if c.is_none() {
        return None;
    }
    cached(c, surface_map, |c| c.surface(&theme::palette()))
}

/// How many colours were lifted on this thread so far (the tests count work, not time).
#[cfg(test)]
pub(crate) fn lifts() -> usize {
    CACHE.with(|c| c.borrow().lifts)
}

/// The colour of the person of a mail or card value: by the address (PPL-002) when there is one, else by the name (the note's name or
/// an alias).
pub fn of_person(name: &str, email: &str) -> Colour {
    let by_address = if email.trim().is_empty() { Colour::default() } else { of_email(email) };
    if by_address.is_none() && !name.trim().is_empty() {
        of_name(name)
    } else {
        by_address
    }
}

/// The colour of the person of a Matrix sender: by the Matrix id, else by the name (PPL-016).
pub fn of_sender(user_id: &str, name: &str) -> Colour {
    let by_id = of_matrix(user_id);
    if by_id.is_none() && !name.trim().is_empty() {
        of_name(name)
    } else {
        by_id
    }
}

/// One address of an address list of a mail and the colour of its person.
#[derive(Clone, Debug, PartialEq)]
pub struct Address {
    /// as shown: `Name <address>`, or the address alone
    pub shown: String,
    pub colour: Colour,
}

/// The addresses of a header value (`From`, `To`, `Cc`) with the colour of each, matched by address (PPL-015).
pub fn addresses(list: &str) -> Vec<Address> {
    crate::people::addresses::parse_addresses(list)
        .into_iter()
        .map(|(name, email)| {
            let colour = if email.is_empty() { Colour::default() } else { of_email(&email) };
            let shown = match (name.is_empty(), email.is_empty()) {
                (_, true) => name,
                (true, false) => email,
                (false, false) => format!("{name} <{email}>"),
            };
            Address { shown, colour }
        })
        .collect()
}

/// The colour of the first address of a header value (the sender of a mail list row), matched by address (PPL-015).
pub fn of_first_address(list: &str) -> Colour {
    crate::people::addresses::parse_addresses(list).into_iter().next().map_or_else(Colour::default, |(_, email)| if email.is_empty() { Colour::default() } else { of_email(&email) })
}
