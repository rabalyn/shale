//! When an open diagram is opened again (EXT-364, EXT-360, #1438): a pure decision from two fingerprints of the file. The fingerprints are the vault's [`FileStamp`]s of real files.

use super::reload::{decide, Reload};
use crate::vault::FileStamp;
use test_dir::TestDir;

// spec: EXT-364
#[test]
fn ext_364_a_file_that_is_as_it_was_is_kept_one_that_changed_is_opened_again_and_one_that_is_gone_is_not() {
    let dir = TestDir::new("diagram-reload");
    let path = dir.join("a.boxes");
    crate::fsutil::write_atomic(&path, b"one").unwrap();
    let opened = FileStamp::of(&path);
    assert!(opened.is_some());
    assert_eq!(decide(opened.as_ref(), FileStamp::of(&path).as_ref()), Reload::Keep, "the same file looked at twice");
    // another program saves it: a new file with other bytes
    crate::fsutil::write_atomic(&path, b"two, and longer").unwrap();
    let now = FileStamp::of(&path);
    assert_eq!(decide(opened.as_ref(), now.as_ref()), Reload::Reopen);
    assert_eq!(decide(now.as_ref(), FileStamp::of(&path).as_ref()), Reload::Keep, "after it was opened again it is the one that is kept");
    // it could not be looked at when the diagram was opened: what is there now is a change
    assert_eq!(decide(None, now.as_ref()), Reload::Reopen);
    // it is gone or cannot be read: keep what is open
    std::fs::remove_file(&path).unwrap();
    assert_eq!(decide(now.as_ref(), FileStamp::of(&path).as_ref()), Reload::Gone);
    assert_eq!(decide(None, None), Reload::Gone);
}
