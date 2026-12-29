//! The note type contribution point (EXT-157, EXT-158, #1132): what the manifest's `[[note_types]]` declares. A note type is data only: the
//! name the host shows, the `type:` value of the notes of the add-on and one slot of the theme's palette for its colour (never a fixed
//! colour, so the colour reads in every colour scheme). The text is untrusted like any text an add-on gives (EXT-116); the host checks every
//! entry and skips the bad ones, it never refuses the whole manifest for them.

use crate::validate::{fail, ValidationError};
use serde::{Deserialize, Serialize};

/// How many note types a package may declare (EXT-157).
pub const MAX_NOTE_TYPES: usize = 16;
/// The longest `name`, in characters (EXT-157).
pub const MAX_NOTE_TYPE_NAME: usize = 40;
/// The longest `id` and `value`, in bytes (EXT-157).
pub const MAX_NOTE_TYPE_KEY: usize = 48;
/// The names of the colour slots a note type may ask for, in the order of the host's palette (EXT-157): the first eight are told apart by people
/// with the common kinds of colour blindness, the last two only by people with full colour vision.
pub const COLOUR_SLOTS: [&str; 10] = ["blue", "orange", "green", "yellow", "sky", "red", "purple", "grey", "brown", "lilac"];

/// One `[[note_types]]` entry of a manifest (EXT-157).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteTypeDecl {
    /// 1 to 48 characters of `a-z`, `0-9`, `-` and `_`; the key everywhere is `<addon-id>/<id>`.
    pub id: String,
    /// The text the host shows for the type, plain, at most 40 characters.
    pub name: String,
    /// The `type:` property of the notes of this type. It must be the id of the add-on or start with `<addon-id>-`, lower case.
    pub value: String,
    /// The slot of the palette for the colour: one of [`COLOUR_SLOTS`].
    pub colour: String,
}

impl NoteTypeDecl {
    /// The key `<addon-id>/<id>`.
    pub fn key(&self, addon: &str) -> String {
        format!("{addon}/{}", self.id)
    }

    /// The index of the colour slot, none for a name that is not one.
    pub fn slot(&self) -> Option<usize> {
        COLOUR_SLOTS.iter().position(|s| *s == self.colour)
    }

    /// Whether this entry of add-on `addon` is fine: plain words, a value in the add-on's own namespace that no type of Shale (`reserved`, lower
    /// case) holds, and a colour slot that exists (EXT-157, EXT-158).
    pub fn check(&self, addon: &str, reserved: &[&str]) -> Result<(), ValidationError> {
        let word = |s: &str| !s.is_empty() && s.len() <= MAX_NOTE_TYPE_KEY && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
        if !word(&self.id) || self.id.starts_with(['-', '_']) {
            return Err(fail("note_types.id", format!("{:?} is not 1 to {MAX_NOTE_TYPE_KEY} characters of a-z, 0-9, - and _ that start with a letter or digit", self.id)));
        }
        if self.name.trim().is_empty() || self.name.chars().count() > MAX_NOTE_TYPE_NAME || self.name.chars().any(char::is_control) {
            return Err(fail("note_types.name", format!("is not plain text of 1 to {MAX_NOTE_TYPE_NAME} characters")));
        }
        if !word(&self.value) || !(self.value == addon || self.value.strip_prefix(addon).is_some_and(|rest| rest.starts_with('-') && rest.len() > 1)) {
            return Err(fail("note_types.value", format!("{:?} must be {addon:?} or start with {addon:?}- (a-z, 0-9, - and _)", self.value)));
        }
        if reserved.contains(&self.value.as_str()) {
            return Err(fail("note_types.value", format!("{:?} is a type of Shale", self.value)));
        }
        if self.slot().is_none() {
            return Err(fail("note_types.colour", format!("{:?} is not a colour slot of the theme ({})", self.colour, COLOUR_SLOTS.join(", "))));
        }
        Ok(())
    }
}

/// The note types of add-on `addon` that can be used, and the reason of each bad entry: an entry that is not valid, one that repeats an id or
/// a value (the first stays) and every entry after the 16th are refused; the others stay (EXT-157, EXT-158). `reserved` holds the `type:`
/// values of Shale's own types and of the add-ons before this one, lower case.
pub fn usable_note_types<'a>(addon: &str, list: &'a [NoteTypeDecl], reserved: &[&str]) -> (Vec<&'a NoteTypeDecl>, Vec<String>) {
    let (mut good, mut problems): (Vec<&NoteTypeDecl>, Vec<String>) = (Vec::new(), Vec::new());
    for (i, t) in list.iter().enumerate() {
        if i >= MAX_NOTE_TYPES {
            problems.push(format!("note type {:?}: an add-on has at most {MAX_NOTE_TYPES} note types", t.id));
        } else if good.iter().any(|o| o.id == t.id) {
            problems.push(format!("note type {:?}: the id is declared twice", t.id));
        } else if good.iter().any(|o| o.value == t.value) {
            problems.push(format!("note type {:?}: the value {:?} is already taken by another type of the add-on", t.id, t.value));
        } else if let Err(e) = t.check(addon, reserved) {
            problems.push(format!("note type {:?}: {e}", t.id));
        } else {
            good.push(t);
        }
    }
    (good, problems)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Manifest;

    fn decl(id: &str, value: &str) -> NoteTypeDecl {
        NoteTypeDecl { id: id.into(), name: "Tickets".into(), value: value.into(), colour: "blue".into() }
    }

    // spec: EXT-157
    #[test]
    fn ext_157_the_manifest_reads_note_types_and_a_manifest_without_them_still_reads() {
        let toml = "id = \"wiki\"\nversion = \"0.1.0\"\n[protocol]\nmin = \"1.0\"\nmax = \"1.1\"\n[[note_types]]\nid = \"page\"\nname = \"Pages\"\nvalue = \"wiki-page\"\ncolour = \"green\"\nfuture = 1\n";
        let m: Manifest = toml::from_str(toml).unwrap();
        assert_eq!(m.note_types, vec![NoteTypeDecl { id: "page".into(), name: "Pages".into(), value: "wiki-page".into(), colour: "green".into() }]);
        assert_eq!(m.note_types[0].key("wiki"), "wiki/page");
        let older: Manifest = toml::from_str("id = \"wiki\"\nversion = \"0.1.0\"\n[protocol]\nmin = \"1.0\"\nmax = \"1.1\"\n").unwrap();
        assert!(older.note_types.is_empty());
    }

    // spec: EXT-157
    #[test]
    fn ext_157_a_type_is_plain_words_a_value_of_the_addons_own_namespace_and_a_colour_slot() {
        assert!(decl("ticket", "wiki-ticket").check("wiki", &[]).is_ok());
        assert!(decl("main", "wiki").check("wiki", &[]).is_ok(), "the id of the add-on itself is a value of its namespace");
        let bad = |f: &dyn Fn(&mut NoteTypeDecl)| {
            let mut d = decl("ticket", "wiki-ticket");
            f(&mut d);
            d.check("wiki", &[]).is_err()
        };
        assert!(bad(&|d| d.id = String::new()));
        assert!(bad(&|d| d.id = "Up".into()));
        assert!(bad(&|d| d.id = "-x".into()));
        assert!(bad(&|d| d.id = "x".repeat(49)));
        assert!(bad(&|d| d.name = "  ".into()));
        assert!(bad(&|d| d.name = "x".repeat(41)));
        assert!(bad(&|d| d.name = "a\nb".into()));
        assert!(bad(&|d| d.value = "wikiticket".into()), "a value that merely starts with the id is not in the namespace");
        assert!(bad(&|d| d.value = "wiki-".into()));
        assert!(bad(&|d| d.value = "other-ticket".into()));
        assert!(bad(&|d| d.value = "Wiki-Ticket".into()));
        assert!(bad(&|d| d.value = "wiki-\u{e9}".into()));
        assert!(bad(&|d| d.colour = "#ff0000".into()), "never a fixed colour");
        assert!(bad(&|d| d.colour = String::new()));
        assert_eq!(decl("a", "wiki-a").slot(), Some(0));
        assert_eq!(NoteTypeDecl { colour: "lilac".into(), ..decl("a", "wiki-a") }.slot(), Some(9));
    }

    // spec: EXT-158
    #[test]
    fn ext_158_a_value_of_shale_cannot_be_taken_over_and_a_bad_entry_is_skipped_with_its_reason() {
        let list = vec![decl("a", "wiki-a"), decl("a", "wiki-b"), decl("c", "wiki-a"), decl("d", "mail"), decl("e", "wiki-e")];
        let (good, problems) = usable_note_types("wiki", &list, &["wiki-e"]);
        assert_eq!(good.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["a"], "the first of a repeated id or value stays");
        assert_eq!(problems.len(), 4, "{problems:?}");
        assert!(problems[0].contains("declared twice") && problems[1].contains("already taken") && problems[2].contains("must be"), "{problems:?}");
        assert!(problems[3].contains("type of Shale"), "{problems:?}");
        let mail = [decl("x", "mail")];
        let (shale, why) = usable_note_types("mail", &mail, &["mail"]);
        assert!(shale.is_empty() && why[0].contains("type of Shale"), "an add-on whose id is a type of Shale cannot take it over: {why:?}");
    }

    // spec: EXT-158
    #[test]
    fn ext_158_at_most_16_types_are_used_and_the_rest_are_skipped() {
        let list: Vec<NoteTypeDecl> = (0..20).map(|i| decl(&format!("t{i}"), &format!("wiki-t{i}"))).collect();
        let (good, problems) = usable_note_types("wiki", &list, &[]);
        assert_eq!((good.len(), problems.len()), (MAX_NOTE_TYPES, 4));
        assert!(problems[0].contains("at most 16"), "{problems:?}");
        assert!(usable_note_types("wiki", &[], &[]).0.is_empty());
    }
}
