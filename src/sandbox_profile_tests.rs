//! The profile of the macOS sandbox (SEC-037): pure text built from a policy, tested on every system (only macOS runs it).

use crate::sandbox::{sbpl, Policy};
use std::path::Path;

// spec: SEC-037
#[test]
fn sec_037_the_macos_profile_denies_by_default_and_allows_reading_the_given_folders_and_writing_the_work_folder_only() {
    let policy = Policy { read: vec![Path::new("tex").join("tree"), "/System".into()], write: vec![Path::new("work").to_path_buf(), "/dev/null".into()], ..Policy::default() };
    let text = sbpl::profile(&policy).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(&lines[..2], ["(version 1)", "(deny default)"]);
    let read = lines.iter().find(|l| l.starts_with("(allow file-read*")).unwrap();
    for p in [&policy.read[0], &policy.read[1], &policy.write[0], &policy.write[1]] {
        assert!(read.contains(&format!("(subpath {})", sbpl::literal(p).unwrap())), "{p:?} is read in {read}");
    }
    let write = lines.iter().find(|l| l.starts_with("(allow file-write*")).unwrap();
    assert!(write.contains(&format!("(subpath {})", sbpl::literal(Path::new("/dev/null")).unwrap())) && !write.contains("tree") && !write.contains("System"), "{write}");
    assert!(!text.contains("network"), "no network rule at all: {text}");
    assert!(sbpl::profile(&Policy { network: true, ..policy.clone() }).unwrap().contains("(allow network*)"), "a policy with the network allows it");
    // nothing is writable when no folder is given
    assert!(!sbpl::profile(&Policy::default()).unwrap().contains("file-write"));
}

// spec: SEC-037
#[test]
fn sec_037_a_path_is_quoted_in_the_profile_and_one_with_a_control_character_is_refused() {
    let quoted = sbpl::literal(Path::new("a\"b\\c)(allow network*)")).unwrap();
    assert_eq!(quoted, "\"a\\\"b\\\\c)(allow network*)\"");
    // the quote stays closed: the text has no unescaped quote inside
    let inner = &quoted[1..quoted.len() - 1];
    assert!(!inner.replace("\\\\", "").replace("\\\"", "").contains('"'));
    for bad in ["a\nb", "a\0b", "a\rb", "\u{7f}"] {
        assert!(sbpl::literal(Path::new(bad)).is_none(), "{bad:?}");
        assert!(sbpl::profile(&Policy { read: vec![bad.into()], ..Policy::default() }).is_none());
        assert!(sbpl::profile(&Policy { write: vec![bad.into()], ..Policy::default() }).is_none());
    }
    assert_eq!(sbpl::literal(Path::new("Müller Ordner")).unwrap(), "\"Müller Ordner\"");
}
