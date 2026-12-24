//! For the tests that a waiting value leaves the vault on no path (PPL-061): a waiting file that a note links in every way a file can be linked.

use super::store;
use crate::git::TreeGuard;
use std::path::{Path, PathBuf};

/// The value that waits; nothing that leaves the vault may hold it.
pub(crate) const VALUE: &str = "Zwickau";

/// Writes a waiting file for `Adressbuch/Anna.md` and returns the text of a note that links it and embeds it.
pub(crate) fn linked(root: &Path) -> String {
    let record =
        store::Record { note: PathBuf::from("Adressbuch/Anna.md"), identities: vec![], field: "city".into(), source: "laptop".into(), day: "2026-12-01".into(), kind: store::Kind::Field { value: VALUE.into(), against: "Kiel".into() } };
    let (file, _) = store::add(TreeGuard::shared_test(), root, Path::new("Adressbuch"), &record).unwrap();
    let path = crate::vault::rel_to_string(&file);
    assert!(String::from_utf8(crate::fsutil::read(root.join(&file)).unwrap()).unwrap().contains(VALUE), "the file holds the value");
    let name = path.rsplit('/').next().unwrap();
    format!("# Home\n\n[[Anna]]\n\n![[{name}]]\n\n![[{path}]]\n\n[a]({path})\n\n![b]({path})\n")
}
