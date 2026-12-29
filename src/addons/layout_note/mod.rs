//! The host's generic services for the notes of an add-on that declares a layout (#1020, EXT-095 to EXT-101): a note is
//! the front matter, the `# title` line, the owned sections, the person's heading and what follows it. The add-on sends
//! only the parts it owns (a [`LayoutProposal`](shale_source_protocol::LayoutProposal)); the host renders a new note,
//! merges an update into the person's note byte for byte as `zammad/note.rs` did (ZAM-037 to ZAM-039, ZAM-050 to
//! ZAM-057), fingerprints the owned text, finds the note again by its identity keys, runs the files of a changed
//! section through the host's spool and the media dedup, and writes the result below the add-on's folder. The add-on
//! never reads back the person's text.
//!
//! * [`scalar`]: the values of the front matter (EXT-096).
//! * [`parse`]: a note as the merge reads it.
//! * [`section`]: one owned section: its text, and the compare that says whether it changed (EXT-097).
//! * [`hash`]: the legacy fingerprint of the owned text, written for older Shales and read as the proof that a note is unedited (OWN-015, OWN-017).
//! * [`owned`]: the person's own text: the parts of a note, what its check line says, what an update does with each part (OWN-001 to OWN-019).
//! * [`merge`]: render a new note or merge an update (EXT-097).
//! * [`rewrite`]: the check line and the legacy fingerprint of a note after a rewrite by the host, for the registry of `note_rules` (OWN-013).
//! * [`find`]: the note of an item by its identity keys, and the name of a new one (EXT-099).
//! * [`files`]: the lazy files of a proposal (EXT-101).
//! * [`check`]: a proposal against the manifest's layout (EXT-095, EXT-096).
//! * [`write`]: one proposal written into the vault.
//! * [`link`]: the links to notes of a family (EXT-113), and the links of a retired note that go (EXT-117).
//! * [`safe`]: the one place where the text an add-on proposes is made inert and one line (EXT-116).
//!
//! An add-on may declare several **families** of notes (EXT-111): each family is a [`NoteLayout`] of its own, and
//! [`Families`] is the list of them, the main one first.
//!
//! Compiled for the tests only until the first add-on that writes notes is live (#1020, like `extension::services`).

pub mod check;
pub mod collide;
pub mod files;
pub mod find;
pub mod hash;
pub mod link;
pub mod merge;
pub mod owned;
pub mod parse;
pub mod rewrite;
pub mod safe;
pub mod scalar;
pub mod section;
pub mod write;

#[cfg(test)]
mod callout_tests;
#[cfg(test)]
mod compare_tests;
#[cfg(test)]
mod golden;
#[cfg(test)]
mod merge_tests;
#[cfg(test)]
mod owned_tests;
#[cfg(test)]
mod proof_tests;
#[cfg(test)]
mod reuse_tests;
#[cfg(test)]
mod rewrite_tests;
#[cfg(all(test, unix))]
mod write_race_tests;
#[cfg(test)]
pub mod zammad_fixture;

use shale_source_protocol::NoteLayout;

/// How much of a note's head is read to find its front matter (the keys of an identity and a listing).
pub const HEADER_BYTES: usize = 16_384;

/// The part of the name of a conflict copy that says whose version it holds (EXT-098).
pub const MY_EDIT: &str = " (my edit ";

/// What the code needs to ask of a [`NoteLayout`].
pub trait LayoutExt {
    /// Whether the add-on owns this front-matter key (by name or by prefix).
    fn owns(&self, key: &str) -> bool;
    /// Whether the key is owned by a prefix (the marks of a later phase are kept, EXT-097 a).
    fn owns_by_prefix(&self, key: &str) -> bool;
    /// The fence that opens an owned section's block.
    fn fence(&self) -> String;
    /// The prefix of the entries of a list of which only those are owned.
    fn prefix_of(&self, key: &str) -> Option<&str>;
    /// Whether a list key is merged by union.
    fn is_union(&self, key: &str) -> bool;
    /// Whether a list key is merged by leading union: the proposal's entries first (EXT-111).
    fn is_leading_union(&self, key: &str) -> bool;
    /// The key of the host's fingerprint, when the family has one (EXT-111).
    fn hash(&self) -> Option<&str>;
    /// Whether `key` is the fingerprint key.
    fn is_hash(&self, key: &str) -> bool;
    /// Whether the family has owned sections (EXT-111).
    fn has_sections(&self) -> bool;
    /// Whether a block line belongs to a volatile key of the section compare.
    fn is_volatile_line(&self, line: &str) -> bool;
}

impl LayoutExt for NoteLayout {
    fn owns(&self, key: &str) -> bool {
        self.owned_keys.iter().any(|k| k == key) || self.owns_by_prefix(key)
    }

    fn owns_by_prefix(&self, key: &str) -> bool {
        self.owned_prefixes.iter().any(|p| key.starts_with(p.as_str()))
    }

    fn fence(&self) -> String {
        format!("```{}", self.block_info.as_deref().unwrap_or_default())
    }

    fn prefix_of(&self, key: &str) -> Option<&str> {
        self.prefix_lists.iter().find(|p| p.key == key).map(|p| p.prefix.as_str())
    }

    fn is_union(&self, key: &str) -> bool {
        self.union_keys.iter().any(|k| k == key)
    }

    fn is_leading_union(&self, key: &str) -> bool {
        self.leading_union_keys.iter().any(|k| k == key)
    }

    fn hash(&self) -> Option<&str> {
        self.hash_key.as_deref()
    }

    fn is_hash(&self, key: &str) -> bool {
        self.hash_key.as_deref() == Some(key)
    }

    fn has_sections(&self) -> bool {
        self.block_info.is_some()
    }

    fn is_volatile_line(&self, line: &str) -> bool {
        self.volatile_block_keys.iter().any(|k| line.strip_prefix(k.as_str()).is_some_and(|r| r.starts_with(':')))
    }
}

/// The layout of Zammad's tickets as the manifest of the add-on declares it (EXT-095), for the tests of the host.
#[cfg(test)]
pub fn zammad_layout() -> NoteLayout {
    use shale_source_protocol::PrefixList;
    NoteLayout {
        owned_keys: ["type", "number", "title", "state", "priority", "group", "owner", "customer", "people", "organization", "tags", "created", "updated", "closed", "articles"].iter().map(|s| s.to_string()).collect(),
        owned_prefixes: vec!["zammad-".into()],
        identity_keys: vec!["zammad-account".into(), "zammad-id".into()],
        hash_key: Some("zammad-hash".into()),
        union_keys: vec!["zammad-queries".into()],
        prefix_lists: vec![PrefixList { key: "tags".into(), prefix: "zammad/".into() }],
        late_keys: vec![],
        frozen_key: Some("zammad-anonymized".into()),
        count_key: Some("articles".into()),
        files_folder_key: Some("number".into()),
        volatile_block_keys: vec!["attachments".into()],
        list_keys: vec!["zammad-updated-at".into(), "zammad-queries".into(), "zammad-anonymized".into(), "zammad-state-type".into()],
        person_heading: "## My notes".into(),
        block_info: Some("zammad-article".into()),
        block_id_key: "id".into(),
        family: None,
        folder: None,
        subfolder: None,
        address_book: None,
        leading_union_keys: vec![],
        view: None,
        source_url_key: Some("zammad-url".into()),
    }
}

/// The layout of Zammad's contacts as the manifest declares the family (EXT-111, EXT-114): its own folder, a book, no fingerprint, no
/// sections, and the addresses merged with the new ones first, for the tests of the host.
#[cfg(test)]
pub fn contact_layout() -> NoteLayout {
    use shale_source_protocol::AddressBookDecl;
    NoteLayout {
        family: Some("contact".into()),
        folder: Some("Zammad-Kontakte".into()),
        address_book: Some(AddressBookDecl { kind: "zammad".into(), name: "Zammad contacts".into() }),
        leading_union_keys: vec!["emails".into()],
        owned_keys: ["type", "name", "emails", "phone", "organization", "tags"].iter().map(|s| s.to_string()).collect(),
        owned_prefixes: vec!["zammad-".into()],
        identity_keys: vec!["zammad-account".into(), "zammad-user-id".into()],
        hash_key: None,
        union_keys: vec![],
        prefix_lists: vec![],
        frozen_key: None,
        count_key: None,
        files_folder_key: None,
        volatile_block_keys: vec![],
        list_keys: vec!["zammad-updated-at".into()],
        block_info: None,
        source_url_key: None,
        ..zammad_layout()
    }
}

/// The families of an add-on, the main one first (EXT-111): what a request that names a family is checked against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Families(Vec<NoteLayout>);

impl Families {
    /// The families `layouts`, the main one first; none for an empty list.
    pub fn new(layouts: Vec<NoteLayout>) -> Option<Families> {
        (!layouts.is_empty()).then_some(Families(layouts))
    }

    /// The declared families of a manifest, none when it declares no layout.
    pub fn of(manifest: &shale_source_protocol::Manifest) -> Option<Families> {
        Families::new(manifest.layouts().into_iter().cloned().collect())
    }

    /// The family `name`, or the main one when none is named; an unknown name is an error that names the declared ones (EXT-112).
    pub fn get(&self, name: Option<&str>) -> Result<&NoteLayout, String> {
        match name {
            None => Ok(self.main()),
            Some(n) => self.0.iter().find(|l| l.family_name() == n).ok_or_else(|| format!("the family {n:?} is not declared by this add-on (declared: {})", self.names().join(", "))),
        }
    }

    /// The main family: the first declared.
    pub fn main(&self) -> &NoteLayout {
        &self.0[0]
    }

    /// The names of the families, in order.
    pub fn names(&self) -> Vec<&str> {
        self.0.iter().map(NoteLayout::family_name).collect()
    }

    /// The families other than `layout`'s own.
    pub fn others<'a>(&'a self, layout: &'a NoteLayout) -> impl Iterator<Item = &'a NoteLayout> {
        self.0.iter().filter(move |l| l.family_name() != layout.family_name())
    }
}
