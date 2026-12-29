//! A base as the target of links (EDIT-185): `![[x.base]]` in a note is a link of the vault's index,
//! and a rename or a move rewrites it as it rewrites any other link (ADR-0004, VAULT-016).

use crate::vault::Vault;
use std::path::{Path, PathBuf};

const BASE: &str = "views:\n  - type: table\n    name: Open\n";
const CANVAS: &str = r#"{"nodes":[{"id":"a","type":"file","file":"Tasks.base","x":0,"y":0,"width":200,"height":80},{"id":"b","type":"text","text":"see [[Tasks.base]]","x":0,"y":200,"width":200,"height":80}],"edges":[]}"#;

fn vault(tag: &str) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("bases-links-{tag}"));
    std::fs::create_dir_all(d.join("Archive")).unwrap();
    for (name, text) in [("Tasks.base", BASE), ("Host.md", "# Host\n\n![[Tasks.base]]\n\nand ![[Tasks.base#Open]] and [[Tasks.base|the base]] and [Open](Tasks.base)\n"), ("Plan.md", "see ![[Gone.base]]\n"), ("Overview.canvas", CANVAS)] {
        crate::fsutil::write_atomic(&d.join(name), text.as_bytes()).unwrap();
    }
    (Vault::open(&d).unwrap(), d)
}

fn linkers(v: &Vault, rel: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = v.backlinks(Path::new(rel)).into_iter().map(|(p, _)| p).collect();
    out.sort();
    out
}

// spec: EDIT-185
#[test]
fn edit_185_an_embed_of_a_base_and_a_canvas_that_names_it_are_links_of_the_index() {
    let (v, _d) = vault("index");
    assert_eq!(linkers(&v, "Tasks.base"), [PathBuf::from("Host.md"), PathBuf::from("Overview.canvas")], "backlinks of the base: the note with the embeds and the canvas (a file card and a [[link]] in a text card)");
    assert!(v.backlinks(Path::new("Gone.base")).is_empty());
    // a link to a base that is not there is a link that does not resolve
    assert!(v.resolve("Gone.base", Some(Path::new("Plan.md"))).is_none());
    assert_eq!(v.resolve("Tasks.base", Some(Path::new("Host.md"))), Some(PathBuf::from("Tasks.base")));
}

// spec: EDIT-185
#[test]
fn edit_185_renaming_or_moving_a_base_rewrites_its_embeds_and_links_in_notes() {
    let (mut v, d) = vault("rename");
    let done = v.rename(crate::git::TreeGuard::shared_test(), Path::new("Tasks.base"), Path::new("Projects.base"), true).unwrap();
    assert!(done.changed.contains(&PathBuf::from("Host.md")), "{done:?}");
    let host = std::fs::read_to_string(d.join("Host.md")).unwrap();
    assert_eq!(host, "# Host\n\n![[Projects.base]]\n\nand ![[Projects.base#Open]] and [[Projects.base|the base]] and [Open](Projects.base)\n", "the embed, the heading, the alias and the markdown link keep their shape");
    assert_eq!(linkers(&v, "Projects.base"), [PathBuf::from("Host.md"), PathBuf::from("Overview.canvas")], "the index follows, the canvas too");
    // a canvas follows too: its file card and its [[link]] (EDIT-190, DRAW-017)
    assert!(done.changed.contains(&PathBuf::from("Overview.canvas")), "{done:?}");
    assert_eq!(std::fs::read_to_string(d.join("Overview.canvas")).unwrap(), CANVAS.replace("Tasks.base", "Projects.base"));
    assert!(std::fs::read_to_string(d.join("Plan.md")).unwrap().contains("![[Gone.base]]"), "a link that was red is left alone");
    // moving it into a folder: a name that still finds the file stays a name
    let (to, done) = v.move_into(crate::git::TreeGuard::shared_test(), Path::new("Projects.base"), Path::new("Archive")).unwrap();
    assert_eq!(to, PathBuf::from("Archive/Projects.base"));
    assert!(std::fs::read_to_string(d.join("Host.md")).unwrap().contains("![[Projects.base]]"), "a name that still finds the file stays a name: {done:?}");
    assert_eq!(v.resolve("Projects.base", Some(Path::new("Host.md"))), Some(to));
    // with "update links" off nothing in the notes changes
    let before = std::fs::read_to_string(d.join("Host.md")).unwrap();
    v.rename(crate::git::TreeGuard::shared_test(), Path::new("Archive/Projects.base"), Path::new("Archive/Other.base"), false).unwrap();
    assert_eq!(std::fs::read_to_string(d.join("Host.md")).unwrap(), before);
}
