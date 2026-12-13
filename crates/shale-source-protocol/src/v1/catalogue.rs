//! The catalogue contribution point (EXT-272, #1239): what the manifest's `[catalogue]` declares. An add-on may ship a folder of template sets
//! that the host offers for one-click import (the LaTeX add-on's built-in sets). The files are data and untrusted like any text an add-on
//! gives (EXT-116); this module only names the folder and the limits, the host reads and checks the files.

use crate::validate::{fail, Validate, ValidationError};
use serde::{Deserialize, Serialize};

/// The most entries a catalogue may list (EXT-272).
pub const MAX_CATALOGUE_ENTRIES: usize = 64;
/// The most files of one catalogue, the index included (EXT-272).
pub const MAX_CATALOGUE_FILES: usize = 512;
/// The most bytes of one file of a catalogue (EXT-272).
pub const MAX_CATALOGUE_FILE_BYTES: usize = 256 * 1024;
/// The most bytes of all the files of a catalogue (EXT-272).
pub const MAX_CATALOGUE_TOTAL: usize = 4 * 1024 * 1024;
/// The longest `dir`, in bytes (EXT-272).
pub const MAX_CATALOGUE_DIR: usize = 32;

/// The `[catalogue]` table of a manifest (EXT-272).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogueDecl {
    /// The folder of the package that holds the sets and their `index.toml`: one plain name of `a-z`, `0-9`, `-` and `_` that starts with a
    /// letter or digit (so it cannot leave the package: no `..`, no separator, no drive).
    pub dir: String,
}

impl Validate for CatalogueDecl {
    fn validate(&self) -> Result<(), ValidationError> {
        let d = &self.dir;
        let ok = !d.is_empty() && d.len() <= MAX_CATALOGUE_DIR && d.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_') && !d.starts_with(['-', '_']);
        if ok {
            Ok(())
        } else {
            Err(fail("catalogue.dir", format!("{d:?} is not 1 to {MAX_CATALOGUE_DIR} characters of a-z, 0-9, - and _ that start with a letter or digit")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Manifest;

    const TOML: &str = "id = \"x\"\nversion = \"1\"\n[protocol]\nmin = \"1.0\"\nmax = \"1.0\"\n[catalogue]\ndir = \"sets\"\nfuture_field = 1\n";

    // spec: EXT-272
    #[test]
    fn ext_272_a_manifest_with_a_catalogue_reads_and_an_old_reader_ignores_the_table() {
        let m: Manifest = toml::from_str(TOML).unwrap();
        assert_eq!(m.catalogue, Some(CatalogueDecl { dir: "sets".into() }));
        m.validate().unwrap();
        let none: Manifest = toml::from_str("id = \"x\"\nversion = \"1\"\n[protocol]\nmin = \"1.0\"\nmax = \"1.0\"\n").unwrap();
        assert!(none.catalogue.is_none());
        let again: Manifest = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(again.catalogue, m.catalogue);
    }

    // spec: EXT-272
    #[test]
    fn ext_272_a_dir_that_is_not_one_plain_name_refuses_the_manifest() {
        let with = |dir: &str| {
            let mut m: Manifest = toml::from_str(TOML).unwrap();
            m.catalogue = Some(CatalogueDecl { dir: dir.into() });
            m.validate()
        };
        assert!(with("sets").is_ok() && with("sets_2").is_ok() && with("a-b").is_ok());
        for bad in ["", "..", "../sets", "a/b", "a\\b", "/sets", "C:", "Sets", "-sets", "_x", ".sets", "sets.d", " sets", "a".repeat(33).as_str()] {
            assert_eq!(with(bad).unwrap_err().field, "catalogue.dir", "{bad:?}");
        }
    }
}
