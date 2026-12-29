//! Person colours (#1182, ADR-0070, PPL-004 to PPL-012): one colour per person, resolved by the core and used by every view and
//! export that shows a person. This module is the **resolver**; the views and the exports only ask it.
//!
//! # What it knows
//!
//! - **Who is a person** ([`is_person`], PPL-004): a note in an address-book folder that is no group (PPL-039) or a note with `type: person`.
//! - **A person's colours** ([`Colour`], PPL-005, PPL-007 to PPL-010): the *own* colour (the front-matter key `colour`, also
//!   `color`: one of the 12 palette names or a strict `#rrggbb`, [`own_of`]), the *group* colour (#1183, always none until
//!   the groups exist, PPL-009) and the *automatic* colour (one of the 12 people linked from the most notes of the last
//!   90 days, sticky and cached, [`auto`]). What is drawn is the [`Colour::shape`]: nothing, one colour, or a split of the
//!   group and the personal colour.
//! - **The palette** ([`palette`], PPL-006): twelve named hues, lifted per theme until they read.
//!
//! # How a view asks
//!
//! The open vault's snapshot is one per process (like the callout types: the editor and the reading view paint deep in the
//! stack). The window sets it once a frame ([`State::frame`], PPL-011: `off` leaves it empty, `set` has no automatic colours).
//! A caller then asks, by what it has:
//!
//! - [`of_path`]: the vault-relative path of a link target (the note a `[[link]]` resolves to);
//! - [`of_email`]: an e-mail address (PPL-002: any address in the person note);
//! - [`of_matrix`]: a Matrix id `@user:server` anywhere in the person note;
//! - [`of_name`]: a name, the note's name or one of its aliases (`Müller, Hans` is `Hans Müller`);
//! - [`Snapshot::of_link`]: the target of a `[[link]]`, as the link text writes it (a path or a name or an alias, PPL-013); [`look`] is what a
//!   link to a person looks like in the theme, cached per theme.
//!
//! Each gives a [`Colour`] (`Colour::default()` is no colour: draw as before). [`generation`] changes when the snapshot does,
//! for a cache of what was drawn. The forms of a colour, each `None` for a person with no colour:
//!
//! | form | call | what it is |
//! |---|---|---|
//! | text in the theme | [`Colour::text`] | one colour (personal, else group), 4.5:1 on the window's backgrounds |
//! | surface in the theme | [`Colour::surface`] | one colour, or a split (left group, right personal), 3:1 |
//! | paper | [`Colour::paper`], [`Colour::paper_hex`] | `[u8; 3]` and lowercase `#rrggbb` (PDF, TeX, Typst, Word, XWiki) |
//! | site | [`Colour::site_light_hex`], [`Colour::site_dark_hex`] | the two schemes of the stylesheet |
//!
//! A [`Hue`] has the same forms ([`Hue::text`], [`Hue::surface`], [`Hue::paper`] …) for a dot of a single hue. Lifting a hue
//! costs a few contrast sums: cache per `theme::generation()` where a frame draws hundreds of links.

use crate::i18n::tr;
use crate::property_doc::Property;
pub mod auto;
/// The properties of a note read here (EDIT-485).
pub const PROPERTIES: &[Property] = &[Property::new("colour", || tr("property-colour")).fits(&["person", "group"]), Property::new("color", || tr("property-color")).hidden()];

#[cfg(test)]
mod card_tests;
pub mod export;
mod look;
#[cfg(test)]
mod look_tests;
pub mod paint;
pub mod palette;
mod snapshot;
#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
pub mod views;
#[cfg(test)]
pub(crate) mod views_tests;

use crate::theme::Palette;
use eframe::egui::Color32;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub use auto::State;
pub use look::{look, Look};
pub use snapshot::{generation, is_person_note, mode, of_email, of_matrix, of_name, of_path, with_colours, Snapshot};

/// The vault setting `person_colours` (PPL-011).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Mode {
    /// own, group and automatic colours (the default)
    #[default]
    Auto,
    /// own and group colours only
    Set,
    /// no person has a colour
    Off,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Auto, Mode::Set, Mode::Off];

    /// The word of the settings file.
    pub fn word(self) -> &'static str {
        match self {
            Mode::Auto => "auto",
            Mode::Set => "set",
            Mode::Off => "off",
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Mode::Auto
    }
}

/// A word this version does not know is the default, so a settings file of a later version still reads (PPL-011).
impl From<String> for Mode {
    fn from(s: String) -> Mode {
        Mode::ALL.into_iter().find(|m| m.word() == s.trim().to_lowercase()).unwrap_or_default()
    }
}

impl From<Mode> for String {
    fn from(m: Mode) -> String {
        m.word().to_string()
    }
}

/// A hue of a person: one of the 12 named hues of the palette (the index in [`palette::NAMES`]), or a colour of the person's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hue {
    Named(u8),
    Custom([u8; 3]),
}

impl Hue {
    /// The hue a value of the `colour` key names (PPL-005): a palette name in any case, or `#rrggbb` with exactly six hex digits
    /// (no `#rgb`, no blanks inside, no sign); `None` for anything else.
    pub fn parse(value: &str) -> Option<Hue> {
        let v = value.trim();
        if let Some(i) = palette::NAMES.iter().position(|n| n.eq_ignore_ascii_case(v)) {
            return Some(Hue::Named(i as u8));
        }
        let digits = v.strip_prefix('#')?;
        if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        crate::callout::custom::parse_colour(v).map(Hue::Custom)
    }

    /// What is written into the note: the palette name, or lowercase `#rrggbb`.
    pub fn name(self) -> String {
        match self {
            Hue::Named(i) => palette::NAMES[i as usize % palette::NAMES.len()].to_string(),
            Hue::Custom(c) => palette::hex_of(c),
        }
    }

    /// The colour before a theme lifts it.
    pub fn base(self) -> [u8; 3] {
        match self {
            Hue::Named(i) => palette::base(i as usize),
            Hue::Custom(c) => c,
        }
    }

    /// The text form in the theme `p` (4.5:1).
    pub fn text(self, p: &Palette) -> Color32 {
        palette::text_in(p, self.base())
    }

    /// The surface form in the theme `p` (3:1).
    pub fn surface(self, p: &Palette) -> Color32 {
        palette::surface_in(p, self.base())
    }

    /// The paper form (the same in every theme).
    pub fn paper(self) -> [u8; 3] {
        palette::paper(self.base())
    }

    /// The paper form as lowercase `#rrggbb`: the site's light form and the one of XWiki.
    pub fn paper_hex(self) -> String {
        palette::hex_of(self.paper())
    }

    /// The form for the dark scheme of the site, lowercase `#rrggbb`.
    pub fn site_dark_hex(self) -> String {
        palette::hex_of(palette::site_dark(self.base()))
    }
}

/// Where the colour of a person comes from (PPL-012).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Own,
    Group,
    Auto,
    None,
}

impl Source {
    /// The words of the contact card.
    pub fn label(self) -> &'static str {
        match self {
            Source::Own => "own colour",
            Source::Group => "colour of the group",
            Source::Auto => "automatic colour",
            Source::None => "no colour",
        }
    }
}

/// What is drawn for a person (PPL-010).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    None,
    One(Hue),
    /// a group colour and a personal one: where there is a surface, left half group and right half personal with a soft blend
    Split {
        group: Hue,
        personal: Hue,
    },
}

/// A surface colour in the theme: one, or the two halves of a split (PPL-010).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    One(Color32),
    Split { left: Color32, right: Color32 },
}

/// The colours of one person, as the resolver found them (PPL-005, PPL-007, PPL-009). The default is no colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Colour {
    pub own: Option<Hue>,
    /// the colour of the person's group (#1183); none until groups exist (PPL-009)
    pub group: Option<Hue>,
    /// one of the 12 palette hues: the person is among the 12 most linked of the last 90 days (PPL-007)
    pub auto: Option<Hue>,
}

impl Colour {
    /// The personal colour: the own one, else the automatic one (PPL-010).
    pub fn personal(&self) -> Option<Hue> {
        self.own.or(self.auto)
    }

    pub fn is_none(&self) -> bool {
        self.own.is_none() && self.group.is_none() && self.auto.is_none()
    }

    /// What is drawn where there is a surface (PPL-010).
    pub fn shape(&self) -> Shape {
        match (self.group, self.personal()) {
            (Some(group), Some(personal)) => Shape::Split { group, personal },
            (None, Some(h)) | (Some(h), None) => Shape::One(h),
            (None, None) => Shape::None,
        }
    }

    /// The one colour where only one fits: the personal colour, else the group colour (PPL-010).
    pub fn one(&self) -> Option<Hue> {
        self.personal().or(self.group)
    }

    /// Where the one colour comes from.
    pub fn source(&self) -> Source {
        match (self.own, self.auto, self.group) {
            (Some(_), _, _) => Source::Own,
            (None, Some(_), _) => Source::Auto,
            (None, None, Some(_)) => Source::Group,
            _ => Source::None,
        }
    }

    /// The text colour in the theme `p` (a link, a name).
    pub fn text(&self, p: &Palette) -> Option<Color32> {
        self.one().map(|h| h.text(p))
    }

    /// The surface colours in the theme `p` (a dot, a bar, a node, an underline).
    pub fn surface(&self, p: &Palette) -> Option<Surface> {
        match self.shape() {
            Shape::None => None,
            Shape::One(h) => Some(Surface::One(h.surface(p))),
            Shape::Split { group, personal } => Some(Surface::Split { left: group.surface(p), right: personal.surface(p) }),
        }
    }

    /// The paper form of the one colour.
    pub fn paper(&self) -> Option<[u8; 3]> {
        self.one().map(Hue::paper)
    }

    /// The paper form as lowercase `#rrggbb` (XWiki, XWIKI-156 and PPL-021, writes exactly this).
    pub fn paper_hex(&self) -> Option<String> {
        self.one().map(Hue::paper_hex)
    }

    /// The light scheme of the site: the paper form.
    pub fn site_light_hex(&self) -> Option<String> {
        self.paper_hex()
    }

    /// The dark scheme of the site.
    pub fn site_dark_hex(&self) -> Option<String> {
        self.one().map(Hue::site_dark_hex)
    }
}

/// What the `colour` key of a note says (PPL-005).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Own {
    /// no key, or an empty value
    Unset,
    Is(Hue),
    /// a value that is no palette name and no `#rrggbb`: ignored, and the card says so
    Invalid(String),
}

/// The keys that are read, the one Shale writes first.
pub const KEYS: [&str; 2] = ["colour", "color"];

/// The key that holds the value `own_of` reads, and its text; `None` when the note has no such key or its value is empty.
pub fn own_entry(text: &str) -> Option<(&'static str, String)> {
    if !text.starts_with("---") {
        return None;
    }
    let entries = crate::markdown::front_matter_values(text);
    KEYS.iter().find_map(|k| {
        let value = entries.iter().find(|(key, _)| key == k).and_then(|(_, v)| v.first())?.trim().to_string();
        (!value.is_empty()).then_some((*k, value))
    })
}

/// The own colour of a note (PPL-005): `colour`, else `color`; the other of the two is not looked at when the first has a value.
pub fn own_of(text: &str) -> Own {
    match own_entry(text) {
        None => Own::Unset,
        Some((_, v)) => Hue::parse(&v).map_or(Own::Invalid(v), Own::Is),
    }
}

/// The start of a note's text: where the front matter's `type` is.
pub(crate) fn head(text: &str) -> &str {
    let end = (0..=text.len().min(4096)).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
    &text[..end]
}

/// The note has `type: person` in its front matter.
pub fn typed_person(text: &str) -> bool {
    crate::note_types::type_value(head(text)).as_deref() == Some("person")
}

/// Is the note `rel` with this `text` a person note (PPL-004)? In a folder of an address book (`books`, the vault's
/// `book_folders`, PPL-001) that is no group note (PPL-039), or elsewhere with `type: person`. Every rule of the person colours asks this.
pub fn is_person<S: AsRef<str>>(rel: &Path, text: &str, books: &[S]) -> bool {
    if super::books::in_books(rel, books) {
        !super::groups::is_group(text)
    } else {
        typed_person(text)
    }
}

/// The Matrix ids (`@user:server`, lowercased) written anywhere in `text`, in order, each once (PPL-016's matching key). An
/// address like `a@b.de` is no id: an id starts with the `@`.
pub fn matrix_ids_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '(' | ')' | '[' | ']' | ',' | ';' | '"' | '\'' | '|' | '`' | '*')) {
        let w = w.trim_end_matches(['.', ':']);
        let Some((local, server)) = w.strip_prefix('@').and_then(|r| r.split_once(':')) else { continue };
        let local_ok = !local.is_empty() && local.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '=' | '-' | '/' | '+'));
        let server_ok = server.contains('.') && server.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'));
        let id = format!("@{local}:{server}").to_lowercase();
        if local_ok && server_ok && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}
