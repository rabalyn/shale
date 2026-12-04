//! The personal-data check before publishing (SITE-090…SITE-093, ZAM-083): the notes the rules
//! choose and the vault files the site copies are scanned (`personal_data::scan_vault`) and what
//! the person already allowed is taken away. A note or folder the rules do not choose is not
//! scanned: it does not leave the computer.

use super::plan::{Content, Export};
use crate::personal_data::{self, Finding, Memory};
use crate::publish_rules::rules;
use crate::vault::Vault;
use crate::vault_state::VaultSettings;
use std::path::{Path, PathBuf};

/// What the memory of decisions calls this check.
pub const SCOPE: &str = crate::publish_rules::PERSONAL_SCOPE;

/// The files of the vault that `export` publishes: the chosen notes and the files of the vault the
/// site copies (media and other files; those from a library outside the vault are not the vault's).
pub fn published_files(vault: &Vault, export: &Export) -> Vec<PathBuf> {
    let mut rels: Vec<PathBuf> = export.notes.iter().map(|(note, _)| PathBuf::from(note)).collect();
    for f in &export.files {
        if let Content::Copy(p) = &f.content {
            if let Ok(rel) = p.strip_prefix(&vault.root) {
                rels.push(rel.to_path_buf());
            }
        }
    }
    rels
}

/// The findings in what `export` publishes that nobody has allowed yet (SITE-092, SITE-093).
pub fn check(vault: &Vault, export: &Export, settings: &VaultSettings) -> Vec<Finding> {
    let rels = published_files(vault, export);
    let refs: Vec<&Path> = rels.iter().map(PathBuf::as_path).collect();
    let folders: Vec<String> = rules::private_folders(settings).into_iter().map(|(dir, _)| dir).collect();
    Memory::load(&vault.root).open(SCOPE, personal_data::scan_vault(&vault.root, &refs, &folders))
}
