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
//! * [`hash`]: the fingerprint of the owned text (EXT-098).
//! * [`merge`]: render a new note or merge an update (EXT-097).
//! * [`find`]: the note of an item by its identity keys, and the name of a new one (EXT-099).
//! * [`files`]: the lazy files of a proposal (EXT-101).
//! * [`check`]: a proposal against the manifest's layout (EXT-095, EXT-096).
//! * [`write`]: one proposal written into the vault.
//!
//! Compiled for the tests only until the first add-on that writes notes is live (#1020, like `extension::services`).

pub mod check;
pub mod collide;
pub mod files;
pub mod find;
pub mod hash;
pub mod merge;
pub mod parse;
pub mod scalar;
pub mod section;
pub mod write;

#[cfg(test)]
mod compare_tests;
#[cfg(test)]
mod merge_tests;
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
        format!("```{}", self.block_info)
    }

    fn prefix_of(&self, key: &str) -> Option<&str> {
        self.prefix_lists.iter().find(|p| p.key == key).map(|p| p.prefix.as_str())
    }

    fn is_union(&self, key: &str) -> bool {
        self.union_keys.iter().any(|k| k == key)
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
        hash_key: "zammad-hash".into(),
        union_keys: vec!["zammad-queries".into(), "people".into()],
        prefix_lists: vec![PrefixList { key: "tags".into(), prefix: "zammad/".into() }],
        late_keys: vec![],
        frozen_key: Some("zammad-anonymized".into()),
        count_key: Some("articles".into()),
        files_folder_key: Some("number".into()),
        volatile_block_keys: vec!["attachments".into()],
        list_keys: vec!["zammad-updated-at".into(), "zammad-queries".into(), "zammad-anonymized".into()],
        person_heading: "## My notes".into(),
        block_info: "zammad-article".into(),
        block_id_key: "id".into(),
    }
}
