//! XWIKI-097, XWIKI-099: the status file, its round trip, its limits and the check of every key.

use super::model::{key_ok, read, write, Entry, State, Status, MAX_FILE, MAX_ORPHANS, MAX_TEXT};

fn entry(key: &str, state: State, sent: Option<&str>) -> Entry {
    Entry { entry: key.into(), state, sent: sent.map(str::to_string), text: String::new(), url: None }
}

fn bytes(entries: &[Entry]) -> Vec<u8> {
    Status { at: 1_700_000_000, entries: entries.to_vec() }.to_bytes()
}

// spec: XWIKI-097
#[test]
fn xwiki_097_the_status_file_has_the_shape_of_the_add_on_api_and_survives_a_round_trip() {
    let dir = test_dir::TestDir::new("push-status-round");
    let path = dir.join(".shale").join("xwiki-status.json");
    let status = Status {
        at: 1_700_000_000,
        entries: vec![
            Entry { entry: "Wiki/A.md".into(), state: State::InSync, sent: Some("abc".into()), text: String::new(), url: Some("https://wiki.example.org/A".into()) },
            entry("Wiki/B.md", State::Refused, Some("def")),
            entry("Wiki/C.md", State::Failed, None),
            entry("Wiki/Old.md", State::Orphan, None),
        ],
    };
    write(&path, &status).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    for word in ["\"at\"", "\"entries\"", "\"entry\"", "\"state\"", "\"in_sync\"", "\"refused\"", "\"failed\"", "\"orphan\"", "\"sent\"", "\"url\""] {
        assert!(text.contains(word), "{word} in {text}");
    }
    let (back, dropped) = read(&path).unwrap().unwrap();
    assert_eq!(back, status);
    assert_eq!((dropped.entries, dropped.orphans), (0, 0));
    assert!(read(&dir.join("nothing.json")).unwrap().is_none(), "no file: no status, no error");
}

// spec: XWIKI-097
#[test]
fn xwiki_097_a_file_that_is_not_json_or_is_over_4_mb_is_not_used() {
    assert!(Status::parse(b"not json").unwrap_err().contains("not valid"));
    assert!(Status::parse(b"[1, 2]").is_err());
    let big = vec![b' '; MAX_FILE as usize + 1];
    assert!(Status::parse(&big).unwrap_err().contains("4 MB"));
    let dir = test_dir::TestDir::new("push-status-big");
    let path = dir.join("big.json");
    std::fs::write(&path, &big).unwrap();
    assert!(read(&path).unwrap_err().contains("4 MB"));
}

// spec: XWIKI-097
#[test]
fn xwiki_097_an_in_sync_entry_needs_its_sent_hash_and_text_is_cut_to_80_plain_characters() {
    let long = format!("one\ntwo {}", "x".repeat(200));
    let mut with_text = entry("A.md", State::Refused, None);
    with_text.text = long;
    let (status, dropped) = Status::parse(&bytes(&[entry("B.md", State::InSync, None), entry("C.md", State::InSync, Some("")), entry("D.md", State::InSync, Some("h")), with_text])).unwrap();
    let keys: Vec<&str> = status.entries.iter().map(|e| e.entry.as_str()).collect();
    assert_eq!(keys, ["D.md", "A.md"], "an in_sync entry with no sent is dropped");
    assert_eq!(dropped.entries, 2);
    let text = &status.get("A.md").unwrap().text;
    assert_eq!(text.chars().count(), MAX_TEXT);
    assert!(!text.contains('\n'), "control characters are made plain");
}

// spec: XWIKI-097, XWIKI-099
#[test]
fn xwiki_099_a_key_that_is_no_vault_path_is_refused_like_a_path_of_an_add_on() {
    // ADDON-003: no .., no absolute path, no drive, no UNC, no backslash, nothing a system cannot hold
    for bad in ["../x.md", "a/../../x.md", "/abs/x.md", "C:/x.md", "//server/share/x.md", "a\\b.md", "a/b:c.md", "", ".", "a//b.md", "a/ b /c.md", "NUL.md", "x?.md", "a/./b.md"] {
        assert!(!key_ok(bad), "{bad:?} must be refused");
    }
    for good in ["A.md", "Wiki/Team X/Note.md", "Ünï/cöde.md", "a b/c d.md"] {
        assert!(key_ok(good), "{good:?} must be kept");
    }
    let entries: Vec<Entry> = ["../x.md", "/abs.md", "ok.md"].iter().map(|k| entry(k, State::Orphan, None)).collect();
    let (status, dropped) = Status::parse(&bytes(&entries)).unwrap();
    assert_eq!(status.entries.len(), 1);
    assert_eq!(status.entries[0].entry, "ok.md");
    assert_eq!(dropped.entries, 2);
    let twice = Status::parse(&bytes(&[entry("a.md", State::InSync, Some("1")), entry("a.md", State::Orphan, None)])).unwrap();
    assert_eq!(twice.0.entries.len(), 1, "one entry for a key, the first");
}

// spec: XWIKI-099
#[test]
fn xwiki_099_at_most_2000_orphan_entries_are_kept_and_the_rest_are_counted() {
    let mut entries: Vec<Entry> = (0..MAX_ORPHANS + 5).map(|i| entry(&format!("Gone/n{i}.md"), State::Orphan, None)).collect();
    entries.push(entry("Here.md", State::InSync, Some("h")));
    let (status, dropped) = Status::parse(&bytes(&entries)).unwrap();
    assert_eq!(status.entries.iter().filter(|e| e.state == State::Orphan).count(), MAX_ORPHANS);
    assert_eq!(dropped.orphans, 5);
    assert!(status.get("Here.md").is_some(), "the other states do not count against the limit");
}

// spec: XWIKI-097
#[test]
fn xwiki_097_the_path_of_an_entry_is_built_from_its_parts() {
    let e = entry("Wiki/Team X/Note.md", State::InSync, Some("h"));
    assert_eq!(e.path(), ["Wiki", "Team X", "Note.md"].iter().collect::<std::path::PathBuf>());
}
