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

/// The id of a type that is a `type:` value of the vault's own starts with this (LINK-067).
pub const VALUE_PREFIX: &str = "value:";
/// The most `type:` values the vault gives types, and the most characters of one (LINK-067): the text of a vault is untrusted.
pub const MAX_VALUES: usize = 200;
pub const MAX_VALUE_CHARS: usize = 64;

/// One of Shale's own types: the `type:` values it is recognised by (none: by its file or the graph) and the slot of the palette (LINK-064).
struct Base {
    id: &'static str,
    values: &'static [&'static str],
    slot: usize,
}

/// Shale's own types in the order of their list, without [`OTHER`], which is always last. The imports that are part of Shale write their `type:`
/// (mail `email`, calendar `event`, feeds `social-post`, the web clipper `web-clip`, the chat archive `chat-*`).
const BASE: [Base; 9] = [
    Base { id: NOTE, values: &["note"], slot: 7 },
    Base { id: DRAWING, values: &[], slot: 2 },
    Base { id: BOARD, values: &["board"], slot: 6 },
    Base { id: PERSON, values: &["person", "contact"], slot: 1 },
    Base { id: MAIL, values: &["email"], slot: 0 },
    Base { id: EVENT, values: &["event"], slot: 3 },
    Base { id: CLIPPING, values: &["web-clip", "social-post"], slot: 4 },
    Base { id: CHAT, values: &["chat-archive", "chat-messages", "chat-thread"], slot: 9 },
    Base { id: MISSING, values: &[], slot: 5 },
];
/// The name of a type of Shale in the language of the window (the registry is made again when the language changes, see `settings_note_types`).
fn base_name(id: &str) -> String {
    use crate::i18n::tr;
    match id {
        NOTE => tr("note-type-notes"),
        DRAWING => tr("note-type-drawings"),
        BOARD => tr("note-type-boards"),
        PERSON => tr("note-type-persons"),
        MAIL => tr("note-type-mails"),
        EVENT => tr("note-type-events"),
        CLIPPING => tr("note-type-clippings"),
        CHAT => tr("note-type-chats"),
        MISSING => tr("note-type-missing"),
        _ => tr("note-type-other"),
    }
}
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
    /// The add-on that declared it; none for a type of Shale and for a value of the vault's own (LINK-067).
    pub addon: Option<String>,
    /// A value of an add-on that is switched off, which notes of the vault still have: listed under its own name, dimmed (LINK-067).
    pub dimmed: bool,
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
            r.types.push(TypeInfo { id: b.id.to_string(), name: base_name(b.id), slot: b.slot, addon: None, dimmed: false });
            r.values.extend(b.values.iter().map(|v| (v.to_string(), at)));
        }
        for (addon, decls) in addons {
            let taken: Vec<String> = r.values.iter().map(|(v, _)| v.clone()).collect();
            let reserved: Vec<&str> = taken.iter().map(String::as_str).collect();
            let (good, problems) = usable_note_types(addon, decls, &reserved);
            for t in good {
                let Some(slot) = t.slot() else { continue };
                let at = r.types.len();
                r.types.push(TypeInfo { id: t.key(addon), name: t.name.trim().to_string(), slot, addon: Some(addon.to_string()), dimmed: false });
                r.values.push((t.value.clone(), at));
            }
            for p in problems {
                tracing::warn!("the add-on {addon}: {p}");
                r.problems.push(format!("{addon}: {p}"));
            }
        }
        r.types.push(TypeInfo { id: OTHER.to_string(), name: base_name(OTHER), slot: OTHER_SLOT, addon: None, dimmed: false });
        r
    }

    /// The values the vault's notes have that no type knows yet become types of their own (LINK-067): `found` is [`count_values`] of the vault,
    /// `off` the add-ons that are installed and switched off, with their note types. A value an off add-on declares is listed under the
    /// add-on's name for it, dimmed, with its own key and slot (a colour chosen for it stays); any other value is a type named like the value,
    /// with the slot its hash gives ([`value_slot`]). They come before **Other**, which stays last for the files that are no note or drawing.
    pub fn learn(&mut self, found: &[(String, usize)], off: &[(&str, &[NoteTypeDecl])]) {
        let mut declared: Vec<(String, TypeInfo)> = Vec::new();
        for (addon, decls) in off {
            let taken: Vec<String> = self.values.iter().map(|(v, _)| v.clone()).collect();
            let reserved: Vec<&str> = taken.iter().map(String::as_str).collect();
            for t in usable_note_types(addon, decls, &reserved).0 {
                let Some(slot) = t.slot() else { continue };
                declared.push((t.value.clone(), TypeInfo { id: t.key(addon), name: t.name.trim().to_string(), slot, addon: Some(addon.to_string()), dimmed: true }));
            }
        }
        for (value, _) in found.iter().take(MAX_VALUES) {
            if self.values.iter().any(|(v, _)| v == value) {
                continue;
            }
            let info = match declared.iter().find(|(v, _)| v == value) {
                Some((_, info)) if self.get(&info.id).is_none() => info.clone(),
                Some(_) => continue,
                None => TypeInfo { id: format!("{VALUE_PREFIX}{value}"), name: value.clone(), slot: value_slot(value), addon: None, dimmed: false },
            };
            let at = self.types.len() - 1;
            self.types.insert(at, info);
            self.values.push((value.clone(), at));
        }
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
}

/// The `type:` of the front matter of a note, lower case without quotes; none without front matter or with an empty value.
pub fn type_value(text: &str) -> Option<String> {
    // a byte order mark in front of the text (the text of a file that was not read by the vault) hides the front matter (#1479)
    let text = crate::vault::without_mark(text);
    if !text.trim_start().starts_with("---") {
        return None;
    }
    let (_, values) = crate::markdown::front_matter_values(text).into_iter().find(|(k, _)| k == "type")?;
    values.into_iter().map(|v| v.trim().trim_matches(['"', '\'']).trim().chars().filter(|c| !c.is_control()).collect::<String>().to_lowercase()).find(|v| !v.is_empty())
}

/// The `type:` values of the notes `values` (each as [`type_value`] gives it) with how many notes have each: the ones of 1 to
/// [`MAX_VALUE_CHARS`] characters, the [`MAX_VALUES`] most frequent (a tie by the value), in the order of the values (LINK-067). One pass over
/// the values; the vault keeps the counts itself per file and gives them through [`limit_counts`], so it makes no such pass (LINK-067).
#[cfg(test)]
pub fn count_values(values: impl Iterator<Item = String>) -> Vec<(String, usize)> {
    SCANS.with(|s| s.set(s.get() + 1));
    let mut count: std::collections::HashMap<String, usize> = Default::default();
    for v in values.filter(|v| v.chars().count() <= MAX_VALUE_CHARS) {
        *count.entry(v).or_default() += 1;
    }
    limit_counts(&count)
}

/// The counts of the `type:` values the vault keeps (each value already of 1 to [`MAX_VALUE_CHARS`] characters) as the list of LINK-067: the
/// [`MAX_VALUES`] most frequent (a tie by the value), in the order of the values. It works on the distinct values, not on the notes.
pub fn limit_counts(count: &std::collections::HashMap<String, usize>) -> Vec<(String, usize)> {
    let mut list: Vec<(String, usize)> = count.iter().map(|(v, n)| (v.clone(), *n)).collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    list.truncate(MAX_VALUES);
    list.sort();
    list
}

#[cfg(test)]
thread_local! {
    /// How many passes over the values [`count_values`] made on this thread (the tests count them).
    pub(crate) static SCANS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The slot of the palette a `type:` value gets: a hash of its bytes (FNV-1a, which never changes), so the colour does not move when other
/// types come and go (LINK-067).
pub fn value_slot(value: &str) -> usize {
    let hash = value.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    (hash % 10) as usize
}
