//! The shape set contribution point (SHAPE-001, ADR-0082): what the manifest's `[[shape_sets]]` declares. A shape set is a folder of data
//! files that the add-on ships; the host reads and checks them itself, no add-on process runs for it, and nothing here reads a file.

use crate::validate::{fail, Validate, ValidationError};
use serde::{Deserialize, Serialize};

/// How many shape sets a package may ship (SHAPE-001).
pub const MAX_SHAPE_SETS: usize = 64;
/// The longest `name`, in characters (SHAPE-001).
pub const MAX_SHAPE_SET_NAME: usize = 80;
/// The longest `id`, in bytes (the key rules of EXT-043).
pub const MAX_SHAPE_SET_ID: usize = 48;

/// One `[[shape_sets]]` entry of a manifest (SHAPE-001).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShapeSetDecl {
    /// 1 to 48 characters of `a-z`, `0-9`, `-` and `_` that start with a letter or digit.
    pub id: String,
    /// The name of the library that a person reads, plain, at most 80 characters.
    pub name: String,
    /// The folder of the set in the package: exactly `shapes/<id>`.
    pub dir: String,
}

impl Validate for ShapeSetDecl {
    fn validate(&self) -> Result<(), ValidationError> {
        let ok = !self.id.is_empty() && self.id.len() <= MAX_SHAPE_SET_ID && self.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_') && !self.id.starts_with(['-', '_']);
        if !ok {
            return Err(fail("shape_sets.id", format!("{:?} is not 1 to {MAX_SHAPE_SET_ID} characters of a-z, 0-9, - and _ that start with a letter or digit", self.id)));
        }
        if self.name.trim().is_empty() || self.name.chars().count() > MAX_SHAPE_SET_NAME || self.name.chars().any(char::is_control) {
            return Err(fail("shape_sets.name", format!("is not plain text of 1 to {MAX_SHAPE_SET_NAME} characters")));
        }
        // exactly `shapes/<id>`: this is also what keeps the folder inside the package (no `..`, no drive, no absolute path, ADDON-003)
        if self.dir != format!("shapes/{}", self.id) {
            return Err(fail("shape_sets.dir", format!("must be exactly shapes/{}", self.id)));
        }
        Ok(())
    }
}

/// The shape sets of a manifest that can be used, and the reason of each bad entry: an entry that is not valid, one that repeats an id (the
/// first stays) and every entry after the 64th are refused; the others stay (SHAPE-001).
pub fn usable_shape_sets(list: &[ShapeSetDecl]) -> (Vec<&ShapeSetDecl>, Vec<String>) {
    let (mut good, mut problems): (Vec<&ShapeSetDecl>, Vec<String>) = (Vec::new(), Vec::new());
    for (i, s) in list.iter().enumerate() {
        if i >= MAX_SHAPE_SETS {
            problems.push(format!("shape set {:?}: a package has at most {MAX_SHAPE_SETS} shape sets", s.id));
        } else if good.iter().any(|o| o.id == s.id) {
            problems.push(format!("shape set {:?}: the id is declared twice", s.id));
        } else if let Err(e) = s.validate() {
            problems.push(format!("shape set {:?}: {e}", s.id));
        } else {
            good.push(s);
        }
    }
    (good, problems)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Manifest;

    const HEAD: &str = "id = \"x\"\nversion = \"1\"\n[protocol]\nmin = \"1.0\"\nmax = \"1.0\"\n";

    fn decl(id: &str, name: &str, dir: &str) -> ShapeSetDecl {
        ShapeSetDecl { id: id.into(), name: name.into(), dir: dir.into() }
    }

    // spec: SHAPE-001
    #[test]
    fn shape_001_a_manifest_names_its_shape_sets_and_an_old_reader_ignores_the_table() {
        let m: Manifest = toml::from_str(&format!("{HEAD}[[shape_sets]]\nid = \"it\"\nname = \"IT\"\ndir = \"shapes/it\"\nfuture = 1\n")).unwrap();
        assert_eq!(m.shape_sets, vec![decl("it", "IT", "shapes/it")]);
        m.validate().unwrap();
        let none: Manifest = toml::from_str(HEAD).unwrap();
        assert!(none.shape_sets.is_empty());
    }

    // spec: SHAPE-001
    #[test]
    fn shape_001_a_bad_entry_is_refused_by_name_and_the_others_stay() {
        let long_id = "a".repeat(49);
        let long_name = "n".repeat(81);
        let list = [
            decl("good", "Good", "shapes/good"),
            decl("Bad", "x", "shapes/Bad"),
            decl("", "x", "shapes/"),
            decl("-x", "x", "shapes/-x"),
            decl(&long_id, "x", &format!("shapes/{long_id}")),
            decl("n", &long_name, "shapes/n"),
            decl("c", "a\nb", "shapes/c"),
            decl("out", "x", "../out"),
            decl("abs", "x", "/shapes/abs"),
            decl("other", "x", "shapes/good"),
            decl("good", "Again", "shapes/good"),
            decl("two", "Two", "shapes/two"),
        ];
        let (good, problems) = usable_shape_sets(&list);
        assert_eq!(good.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["good", "two"]);
        assert_eq!(problems.len(), 10);
        assert!(problems.iter().all(|p| p.starts_with("shape set ")));
        let many: Vec<ShapeSetDecl> = (0..70).map(|i| decl(&format!("s{i}"), "S", &format!("shapes/s{i}"))).collect();
        assert_eq!(usable_shape_sets(&many).0.len(), MAX_SHAPE_SETS);
    }
}
