//! The note types (LINK-060, LINK-061, #1132): the registry of what a note can be, for the colours of the graph and the switches of its filter.
//! A type has an id, a name and the way a note is recognised: its file (a drawing), the graph (a missing note) or the `type:` property of its
//! front matter. Shale's own types are a table here; the add-ons declare theirs in the manifest (`[[note_types]]`, EXT-157), data only, and the
//! registry takes those of the add-ons that are **switched on**: the notes of a type whose add-on is off or gone fall under **Other**.
//!
//! [`type_value`] and [`Registry::classify`] are cheap, but they read the text of a note: a graph calls them when it is built (with the day of
//! each note), never per frame. The colours are in [`colours`].

#[cfg(test)]
mod colour_tests;
pub mod colours;
#[cfg(test)]
mod tests;

use crate::vault::FileKind;
use shale_source_protocol::{usable_note_types, NoteTypeDecl};

pub const NOTE: &str = "note";
pub const DRAWING: &str = "drawing";
pub const BOARD: &str = "board";
pub const PERSON: &str = "person";
pub const MAIL: &str = "mail";
pub const EVENT: &str = "event";
pub const CLIPPING: &str = "clipping";
pub const CHAT: &str = "chat";
pub const MISSING: &str = "missing";
/// A note whose `type:` is none of the types there are, and one of an add-on that is off or removed.
pub const OTHER: &str = "other";

/// One of Shale's own types: the `type:` values it is recognised by (none: by its file or the graph) and the slot of the palette (LINK-064).
struct Base {
    id: &'static str,
    name: &'static str,
    values: &'static [&'static str],
    slot: usize,
}

/// Shale's own types in the order of their list, without [`OTHER`], which is always last. The imports that are part of Shale write their `type:`
/// (mail `email`, calendar `event`, feeds `social-post`, the web clipper `web-clip`, the chat archive `chat-*`).
const BASE: [Base; 9] = [
    Base { id: NOTE, name: "Notes", values: &["note"], slot: 7 },
    Base { id: DRAWING, name: "Drawings", values: &[], slot: 2 },
    Base { id: BOARD, name: "Boards", values: &["board"], slot: 6 },
    Base { id: PERSON, name: "Persons", values: &["person", "contact"], slot: 1 },
    Base { id: MAIL, name: "Mails", values: &["email"], slot: 0 },
    Base { id: EVENT, name: "Events", values: &["event"], slot: 3 },
    Base { id: CLIPPING, name: "Clippings and posts", values: &["web-clip", "social-post"], slot: 4 },
    Base { id: CHAT, name: "Chat archives", values: &["chat-archive", "chat-messages", "chat-thread"], slot: 9 },
    Base { id: MISSING, name: "Missing notes", values: &[], slot: 5 },
];
/// The slot of [`OTHER`].
const OTHER_SLOT: usize = 8;

/// A type of the registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeInfo {
    /// `note`, `person`… for a type of Shale; `<addon-id>/<id>` for one of an add-on.
    pub id: String,
    pub name: String,
    /// The slot of the palette that colours it (index into `shale_source_protocol::COLOUR_SLOTS`).
    pub slot: usize,
    /// The add-on that declared it; none for a type of Shale.
    pub addon: Option<String>,
}

/// The types there are: those of Shale and of the add-ons that are on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registry {
    types: Vec<TypeInfo>,
    /// `type:` value (lower case) and the index of its type in `types`.
    values: Vec<(String, usize)>,
    /// One line for each entry of an add-on that was skipped (EXT-158).
    problems: Vec<String>,
}

impl Registry {
    /// The types of Shale and those of the add-ons `addons` (the id of each add-on that is on, with the note types of its manifest). A type of an
    /// add-on that takes a value of Shale or of an add-on before it, is outside the add-on's namespace or is not valid is skipped and logged
    /// (EXT-158).
    pub fn new(addons: &[(&str, &[NoteTypeDecl])]) -> Registry {
        let mut r = Registry { types: Vec::new(), values: Vec::new(), problems: Vec::new() };
        for b in &BASE {
            let at = r.types.len();
            r.types.push(TypeInfo { id: b.id.to_string(), name: b.name.to_string(), slot: b.slot, addon: None });
            r.values.extend(b.values.iter().map(|v| (v.to_string(), at)));
        }
        for (addon, decls) in addons {
            let taken: Vec<String> = r.values.iter().map(|(v, _)| v.clone()).collect();
            let reserved: Vec<&str> = taken.iter().map(String::as_str).collect();
            let (good, problems) = usable_note_types(addon, decls, &reserved);
            for t in good {
                let Some(slot) = t.slot() else { continue };
                let at = r.types.len();
                r.types.push(TypeInfo { id: t.key(addon), name: t.name.trim().to_string(), slot, addon: Some(addon.to_string()) });
                r.values.push((t.value.clone(), at));
            }
            for p in problems {
                tracing::warn!("the add-on {addon}: {p}");
                r.problems.push(format!("{addon}: {p}"));
            }
        }
        r.types.push(TypeInfo { id: OTHER.to_string(), name: "Other".to_string(), slot: OTHER_SLOT, addon: None });
        r
    }

    /// The types in the order of their list: Shale's, those of the add-ons, **Other** last.
    pub fn list(&self) -> &[TypeInfo] {
        &self.types
    }

    /// The type with this id.
    pub fn get(&self, id: &str) -> Option<&TypeInfo> {
        self.types.iter().find(|t| t.id == id)
    }

    /// What was wrong with the entries of the add-ons, one line each.
    pub fn problems(&self) -> &[String] {
        &self.problems
    }

    /// The id of the type of a note: a missing note, a drawing, or by the `type:` value of its front matter (`value`, see [`type_value`]); a note
    /// without one is a **note**, and a value no type has is **other**. A file that is not a note or a drawing is **other**.
    pub fn classify(&self, kind: FileKind, missing: bool, value: Option<&str>) -> &str {
        if missing {
            return MISSING;
        }
        match (kind, value) {
            (FileKind::Drawing, _) => DRAWING,
            (FileKind::Note, None) => NOTE,
            (FileKind::Note, Some(v)) => self.values.iter().find(|(x, _)| x == v).map_or(OTHER, |(_, i)| self.types[*i].id.as_str()),
            _ => OTHER,
        }
    }

    /// [`Registry::classify`] for the text of a note.
    pub fn classify_text(&self, kind: FileKind, missing: bool, text: Option<&str>) -> &str {
        self.classify(kind, missing, text.and_then(type_value).as_deref())
    }
}

/// The `type:` of the front matter of a note, lower case without quotes; none without front matter or with an empty value.
pub fn type_value(text: &str) -> Option<String> {
    if !text.starts_with("---") {
        return None;
    }
    let (_, values) = crate::markdown::front_matter_values(text).into_iter().find(|(k, _)| k == "type")?;
    values.into_iter().map(|v| v.trim().trim_matches(['"', '\'']).trim().to_lowercase()).find(|v| !v.is_empty())
}
