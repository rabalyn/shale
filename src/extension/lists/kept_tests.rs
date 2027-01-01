use super::*;
use test_dir::TestDir;

const URL: &str = "https://lists.example.test";

fn stored() -> Stored {
    let list = StoredList { id: "l1".into(), name: "Picnic".into(), url: None, content: Some(ListContent::default()), read_at: Some(5) };
    Stored { read_at: Some(5), groups: vec![StoredGroup { id: "g1".into(), name: "Crew Anna".into(), lists: vec![list] }], ..Stored::empty(URL) }
}

// spec: EXT-567
#[test]
fn ext_567_what_is_kept_comes_back_only_for_the_same_address_and_is_removed_with_the_account() {
    let dir = TestDir::new("lists-kept");
    save(dir.path(), "pinboard", "a1", &stored()).unwrap();
    assert_eq!(load(dir.path(), "pinboard", "a1", URL), stored());
    assert_eq!(load(dir.path(), "pinboard", "a1", "https://other.example.test").groups, []);
    assert_eq!(load(dir.path(), "pinboard", "a2", URL).groups, []);
    let host = dir.path().join("shale").join("addon-host");
    assert_eq!(folders(&host).into_iter().map(|(a, _)| a).collect::<Vec<_>>(), ["pinboard"]);
    forget(dir.path(), "pinboard", "a1").unwrap();
    forget(dir.path(), "pinboard", "a1").unwrap();
    assert_eq!(load(dir.path(), "pinboard", "a1", URL).groups, []);
}

// spec: EXT-567
#[test]
fn ext_567_a_damaged_or_newer_file_is_not_read_and_stays_as_it_is() {
    let dir = TestDir::new("lists-damaged");
    let path = file(dir.path(), "pinboard", "a1").unwrap();
    let newer = serde_json::to_vec(&Stored { version: VERSION + 1, ..stored() }).unwrap();
    for bytes in [b"{ not json".to_vec(), newer] {
        crate::kept_file::write_private(&path, &bytes).unwrap();
        assert_eq!(load(dir.path(), "pinboard", "a1", URL), Stored::empty(URL));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
}

// spec: EXT-567
#[test]
fn ext_567_the_times_alone_do_not_make_the_file_another_one() {
    let mut later = stored();
    later.read_at = Some(99);
    later.list_mut("l1").unwrap().read_at = Some(99);
    assert_eq!(later.timeless(), stored().timeless());
    later.list_mut("l1").unwrap().name = "Camp".into();
    assert_ne!(later.timeless(), stored().timeless());
}
