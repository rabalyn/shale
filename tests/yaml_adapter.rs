//! The YAML adapter `crates/serde_yaml` (BUILD-066, #682) as its two big users call it: hayagriva reads and writes its library
//! files through it (`hayagriva::io::from_yaml_str`, `to_yaml_str`), and the YAML files of this repository are read by it and
//! written and read back. The tests of the crate itself are in `crates/serde_yaml/tests/`.

use hayagriva::io::{from_yaml_str, to_yaml_str};
use serde_yaml::Value;
use std::fs;
use std::path::{Path, PathBuf};

/// Small library files of our own: a book, an article inside a proceedings, anchors and aliases, flow lists, quoted values, a
/// literal block, dates in the three forms, text outside ASCII.
const LIBRARY: &str = r#"
crazy-rich:
    type: Book
    title: Crazy Rich Asians
    author: Kwan, Kevin
    date: 2014
    publisher: Anchor Books
    location: New York, NY, US

zygos:
    type: Article
    author:
        - Prekas, George
        - Kogias, Marios
    title:
        value: "ZygOS: Achieving Low Tail Latency for Microsecond-Scale Networked Tasks"
        verbatim: true
    date: 2017
    page-range: 325-341
    serial-number:
        doi: 10.1145/3132747.3132780
    parent:
        - type: Proceedings
          title: Proceedings of the 26th Symposium on Operating Systems Principles
          publisher: Association for Computing Machinery
          location: New York, NY, USA
          serial-number: { isbn: "978-1450350853" }

wwdc:
    type: Article
    author: ["Mehta, Jiten", "Kinnear, Eric"]
    title: Boost Performance and Security with Modern Networking
    date: 2020-06-26
    parent:
        type: Conference
        title:
            value: "{World Wide Developer Conference 2020}"
            short: WWDC 2020
        organization: Apple Inc.
        location: Mountain View, CA

umlaut:
    type: Book
    title: Über Ärger und Größe — 日本語
    author: "Müller, Jörg"
    date: 1995-03
    note: |
        A literal block
        of two lines.
    publisher: &pub Indiana University Press

second:
    type: Book
    title: Another book
    author: Donne, John
    date: 2001
    publisher: *pub
"#;

#[test]
fn build_066_hayagriva_reads_a_library_file() {
    let library = from_yaml_str(LIBRARY).unwrap();
    assert_eq!(library.len(), 5);
    assert_eq!(library.keys().collect::<Vec<_>>(), ["crazy-rich", "zygos", "wwdc", "umlaut", "second"], "in file order");
    assert_eq!(library.nth(0).unwrap().date().unwrap().year, 2014);
    let zygos = library.get("zygos").unwrap();
    assert_eq!(zygos.date().unwrap().year, 2017);
    assert_eq!(zygos.parents().len(), 1);
    assert_eq!(zygos.title().unwrap().to_string(), "ZygOS: Achieving Low Tail Latency for Microsecond-Scale Networked Tasks");
    let umlaut = library.get("umlaut").unwrap();
    assert_eq!(umlaut.title().unwrap().to_string(), "Über Ärger und Größe — 日本語");
    // the alias gives the second book the publisher of the first
    assert!(umlaut.publisher().is_some());
    assert_eq!(format!("{:?}", library.get("second").unwrap().publisher()), format!("{:?}", umlaut.publisher()));
}

#[test]
fn build_066_hayagriva_writes_a_library_that_reads_back_the_same() {
    let library = from_yaml_str(LIBRARY).unwrap();
    let text = to_yaml_str(&library).unwrap();
    let again = from_yaml_str(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    assert_eq!(library.len(), again.len());
    for entry in library.iter() {
        assert_eq!(again.get(entry.key()), Some(entry), "{}", entry.key());
    }
    // and the written text is the same when written again
    assert_eq!(to_yaml_str(&again).unwrap(), text);
}

#[test]
fn build_066_hayagriva_errors_name_the_entry_and_the_place() {
    // the place of the entry is the place of its value: line 5, column 3 (hayagriva's own tests have the same)
    let err = from_yaml_str("a:\n  type: article\n\nb:\n  title: \"Bee movie\"\n").unwrap_err();
    assert!(err.to_string().contains("`b`"), "{err}");
    let location = err.location().expect("a place");
    assert_eq!((location.line(), location.column()), (5, 3));

    let err = from_yaml_str("first-entry:\n  title: \"Missing type\"\n\nsecond-entry:\n  type: article\n  title: \"This one is fine\"\n").unwrap_err();
    assert!(err.to_string().contains("first-entry"), "{err}");
    let location = err.location().expect("a place");
    assert_eq!((location.line(), location.column()), (2, 3));

    // the byte index is where typst puts its mark
    let text = "ü:\n  type: article\n\nb:\n  title: x\n";
    let location = from_yaml_str(text).unwrap_err().location().unwrap();
    assert_eq!(location.index(), text.find("title").unwrap());

    // a syntax error has a place too
    let err = from_yaml_str("a: [1, 2\nb: c\n").unwrap_err();
    assert!(err.location().is_some(), "{err}");
}

fn yaml_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            yaml_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "yml" || e == "yaml") {
            out.push(path);
        }
    }
}

#[test]
fn build_066_the_yaml_files_of_the_repository_are_read_and_written_back() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for dir in [".github", ".forgejo", "tests"] {
        yaml_files(&root.join(dir), &mut files);
    }
    assert!(files.len() >= 10, "the YAML files are found ({})", files.len());
    for path in &files {
        let text = fs::read_to_string(path).unwrap();
        let name = path.strip_prefix(root).unwrap().display();
        let value: Value = serde_yaml::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        let written = serde_yaml::to_string(&value).unwrap_or_else(|e| panic!("{name}: {e}"));
        let back: Value = serde_yaml::from_str(&written).unwrap_or_else(|e| panic!("{name}: {e}\n{written}"));
        assert_eq!(back, value, "{name} written and read back");
        // and by bytes, with the same result
        assert_eq!(serde_yaml::from_slice::<Value>(text.as_bytes()).unwrap(), value, "{name}");
    }
}
