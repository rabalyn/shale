use super::*;

fn put(path: PathBuf, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a folder")).unwrap();
    std::fs::write(path, text).unwrap();
}

// spec: EXT-480, EXT-483
#[test]
fn ext_483_the_index_moves_to_the_cores_place_and_its_caches_go_and_nothing_else() {
    let data = test_dir::TestDir::new("retire-old");
    let old = work_dir(&data, "matrix");
    put(old.join("index.json"), "the index");
    for name in OLD_CACHES {
        put(old.join(name).join("file"), "cache");
    }
    put(old.join("accounts.json"), "accounts");
    put(old.join("link1").join("store.sqlite3"), "keys");
    put(old.join("a-1-v.json"), "state");
    retire_old_places(&data, "matrix");
    assert_eq!(std::fs::read_to_string(host_dir(&data, "matrix").join("index.json")).unwrap(), "the index");
    assert!(!old.join("index.json").exists() && OLD_CACHES.iter().all(|n| !old.join(n).exists()));
    for (kept, text) in [(old.join("accounts.json"), "accounts"), (old.join("link1").join("store.sqlite3"), "keys"), (old.join("a-1-v.json"), "state")] {
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), text);
    }
    retire_old_places(&data, "matrix");
    assert_eq!(std::fs::read_to_string(host_dir(&data, "matrix").join("index.json")).unwrap(), "the index", "a second run changes nothing");
}

// spec: EXT-483
#[test]
fn ext_483_an_index_that_is_there_already_is_not_replaced() {
    let data = test_dir::TestDir::new("retire-both");
    put(work_dir(&data, "x").join("index.json"), "old");
    put(host_dir(&data, "x").join("index.json"), "new");
    retire_old_places(&data, "x");
    assert_eq!(std::fs::read_to_string(host_dir(&data, "x").join("index.json")).unwrap(), "new");
    assert_eq!(std::fs::read_to_string(work_dir(&data, "x").join("index.json")).unwrap(), "old");
}

// spec: EXT-482, EXT-483
#[cfg(unix)]
#[test]
fn ext_483_nothing_is_moved_or_removed_through_a_link() {
    let data = test_dir::TestDir::new("retire-link");
    let other = data.join("other");
    put(other.join("spool").join("file"), "keep");
    put(other.join("index.json"), "keep");
    // the add-on's folder itself is a link
    std::fs::create_dir_all(work_dir(&data, "x").parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&other, work_dir(&data, "x")).unwrap();
    retire_old_places(&data, "x");
    // the entries of the folder are links
    let y = work_dir(&data, "y");
    std::fs::create_dir_all(&y).unwrap();
    std::os::unix::fs::symlink(other.join("spool"), y.join("spool")).unwrap();
    std::os::unix::fs::symlink(other.join("index.json"), y.join("index.json")).unwrap();
    retire_old_places(&data, "y");
    assert_eq!(std::fs::read_to_string(other.join("spool").join("file")).unwrap(), "keep");
    assert_eq!(std::fs::read_to_string(other.join("index.json")).unwrap(), "keep");
    assert!(!host_dir(&data, "x").exists() && !host_dir(&data, "y").exists());
}
