//! What the move would do, counted for the question before the first move (ADDON-041, ADR-0058 §5, #1389). **Read only**: it looks at the vault's
//! index and at the plan ([`super::plan::make`]) and changes nothing, and it never reads the journal of an interrupted move (that is not read or repaired
//! before the yes). The window runs it in the background, on a vault of its own that it opens for the count, so no frame waits for it.

use super::{journal, open_links, plan, retry, Inputs};
use crate::vault::{rel_to_string, Vault};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

/// The notes and files that move from one folder to one folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Group {
    /// The vault-relative folder the notes lie in now; empty: the top folder of the vault.
    pub from: String,
    /// The folder below which they go, vault-relative: `addons/Mail` (the notes go into its year and month folders, their files into its `data` folder).
    pub to: String,
    pub notes: usize,
    /// The files of these notes that move or are copied with them.
    pub files: usize,
}

/// What a move would do now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preview {
    pub groups: Vec<Group>,
    /// How many notes link to something that moves, so their links are rewritten.
    pub rewritten: usize,
    /// Files an earlier run could not move; they are tried again first.
    pub left_files: usize,
    /// A journal of an interrupted move is in the folder (only that it is there is known: it is not read).
    pub interrupted: bool,
    /// Notes whose links an earlier move could not rewrite (the list is read, not changed; ADDON-042).
    pub open_links: usize,
}

/// Count what [`super::run`] would move in `vault`, by its plan.
pub fn make(vault: &Vault, inputs: &Inputs) -> Preview {
    let root: &Path = vault.root.as_path();
    let plan = plan::make(vault, inputs);
    let addons = inputs.settings.addons_folder.trim().trim_matches('/').to_string();
    let mut groups: BTreeMap<(String, String), (usize, usize)> = BTreeMap::new();
    let mut moving: HashSet<&Path> = HashSet::new();
    for item in &plan.items {
        let from = item.from.parent().map(rel_to_string).unwrap_or_default();
        let to = format!("{addons}/{}", item.notes_value.trim_matches('/'));
        let entry = groups.entry((from, to)).or_default();
        entry.0 += 1;
        entry.1 += item.files.len();
        moving.insert(item.from.as_path());
        for f in &item.files {
            moving.insert(f.from.as_path());
        }
    }
    let rewritten = vault.notes.values().map(|n| &**n).chain(vault.drawings.values()).filter(|n| n.resolved.iter().flatten().any(|r| moving.contains(r.as_path()))).count();
    Preview {
        groups: groups.into_iter().map(|((from, to), (notes, files))| Group { from, to, notes, files }).collect(),
        rewritten,
        left_files: retry::read(root).len(),
        interrupted: journal::interrupted(root),
        open_links: open_links::peek(root).entries.len(),
    }
}
