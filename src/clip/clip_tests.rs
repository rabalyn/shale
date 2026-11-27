//! The clip format, its checks, the source address and the spool (CLIP-003 to CLIP-006, CLIP-011, CLIP-032, CLIP-072).

use super::*;
use std::fs;
use std::path::{Path, PathBuf};
use test_dir::TestDir;

/// The clip in a message; any other message is a failure of the test.
fn parse(bytes: &[u8]) -> Result<Clip, Reject> {
    match parse_message(bytes)? {
        Message::Clip(clip) => Ok(clip),
        other => panic!("not a clip: {other:?}"),
    }
}

/// A clip into the spool: the file it is in.
fn store(dir: &Path, message: &[u8]) -> Result<PathBuf, SpoolError> {
    receive(dir, message).map(|file| file.expect("a clip is stored"))
}

fn check_clip_file(path: &Path) -> Result<Clip, SpoolError> {
    match check_spool_file(path)? {
        Message::Clip(clip) => Ok(clip),
        other => panic!("not a clip: {other:?}"),
    }
}

fn clip_json(extra: &str) -> String {
    format!(r#"{{"version":1,"scope":"page","url":"https://example.org/a","title":"A","html":"<p>x</p>"{extra}}}"#)
}

// spec: CLIP-003
#[test]
fn clip_003_a_clip_of_the_format_with_a_known_version_is_read() {
    let clip = parse(clip_json(r#","skipped":true,"images":[{"src":"https://e.org/i.png","mime":"image/png","data":"AAAA"}]"#).as_bytes()).unwrap();
    assert_eq!((clip.version, clip.scope, clip.url.as_str(), clip.title.as_str(), clip.html.as_str()), (1, Scope::Page, "https://example.org/a", "A", "<p>x</p>"));
    assert!(clip.skipped);
    assert_eq!((clip.images[0].src.as_str(), clip.images[0].mime.as_str(), clip.images[0].data.as_str()), ("https://e.org/i.png", "image/png", "AAAA"));
    // the optional fields have defaults
    let plain = parse(clip_json("").as_bytes()).unwrap();
    assert!(!plain.skipped && plain.images.is_empty());
}

// spec: CLIP-003
#[test]
fn clip_003_truncated_non_json_wrong_version_and_wrong_shape_are_refused() {
    let good = clip_json("");
    assert_eq!(parse(&good.as_bytes()[..good.len() - 5]), Err(Reject::NotJson));
    assert_eq!(parse(b"hello"), Err(Reject::NotJson));
    assert_eq!(parse(b""), Err(Reject::NotJson));
    assert_eq!(parse(good.replace("\"version\":1", "\"version\":2").as_bytes()), Err(Reject::Version));
    assert_eq!(parse(good.replace("\"version\":1", "\"version\":\"1\"").as_bytes()), Err(Reject::Version));
    assert_eq!(parse(br#"{"scope":"page"}"#), Err(Reject::Version));
    assert_eq!(parse(b"[1,2]"), Err(Reject::Version));
    for bad in [
        r#"{"version":1,"scope":"page","url":"u","title":"t"}"#,
        r#"{"version":1,"scope":"galaxy","url":"u","title":"t","html":""}"#,
        r#"{"version":1,"scope":"page","url":5,"title":"t","html":""}"#,
        &clip_json(r#","onload":"evil()""#),
        &clip_json(r#","images":[{"src":"s","mime":"m","data":"d","extra":1}]"#),
    ] {
        assert!(matches!(parse(bad.as_bytes()), Err(Reject::Shape(_))), "{bad}");
    }
    assert!(Reject::Version.to_string().contains("version"));
    assert!(Reject::TooLarge.to_string().contains("large"));
    assert!(Reject::NotJson.to_string().contains("JSON"));
    assert!(Reject::Shape("x".into()).to_string().contains('x'));
}

// spec: CLIP-003
#[test]
fn clip_003_a_message_over_64_mib_is_refused_before_it_is_read() {
    assert_eq!(parse(&vec![b' '; MAX_MESSAGE + 1]), Err(Reject::TooLarge));
}

// spec: CLIP-072
#[test]
fn clip_072_the_action_is_save_or_dialog_a_missing_one_is_save_an_unknown_one_is_refused() {
    assert_eq!(parse(clip_json("").as_bytes()).unwrap().action, Action::Save);
    assert_eq!(parse(clip_json(r#","action":"save""#).as_bytes()).unwrap().action, Action::Save);
    assert_eq!(parse(clip_json(r#","action":"dialog""#).as_bytes()).unwrap().action, Action::Dialog);
    assert!(matches!(parse(clip_json(r#","action":"delete""#).as_bytes()), Err(Reject::Shape(_))));
    assert!(matches!(parse(clip_json(r#","action":"Save""#).as_bytes()), Err(Reject::Shape(_))));
}

// spec: CLIP-032
#[test]
fn clip_032_the_source_address_loses_its_fragment_and_token_like_parameters() {
    for (url, want) in [
        ("https://e.org/a", "https://e.org/a"),
        ("https://e.org/a#section", "https://e.org/a"),
        ("https://e.org/a?id=7#x", "https://e.org/a?id=7"),
        ("https://e.org/a?id=7&token=abc&page=2", "https://e.org/a?id=7&page=2"),
        ("https://e.org/a?access_token=abc", "https://e.org/a"),
        ("https://e.org/a?Key=1&AUTH=2&sig=3&session=4&code=5&password=6&q=hello%20world", "https://e.org/a?q=hello%20world"),
        ("https://e.org/a?X-Amz-Security-Token=1&X-Amz-Signature=2&client_secret=3&keyword=rust", "https://e.org/a?keyword=rust"),
        ("https://e.org/a?token", "https://e.org/a"),
        ("https://e.org/a?a=1&&b=2&", "https://e.org/a?a=1&b=2"),
        ("https://e.org/a?", "https://e.org/a"),
        ("https://e.org/a?q=1#frag?token=2", "https://e.org/a?q=1"),
        ("", ""),
    ] {
        assert_eq!(clean_source_url(url), want, "{url}");
    }
}

// spec: CLIP-032
#[test]
fn clip_032_a_clip_is_read_with_a_cleaned_address_and_its_body_is_left_alone() {
    let json = r##"{"version":1,"scope":"page","url":"https://e.org/a?token=1&p=2#top","title":"T","html":"<a href=\"https://e.org/b?token=9#z\">b</a>"}"##;
    let clip = parse(json.as_bytes()).unwrap();
    assert_eq!(clip.url, "https://e.org/a?p=2");
    assert!(clip.html.contains("?token=9#z"));
}

// spec: CLIP-005
#[test]
fn clip_005_the_spool_is_clips_in_the_data_folder_and_one_function_makes_the_path() {
    let dir = spool_dir().unwrap();
    assert_eq!(dir, crate::userdirs::data_dir().unwrap().join("shale").join("clips"));
    assert_eq!(dir, spool_dir().unwrap());
    // never inside a vault or the settings folder
    assert!(!dir.starts_with(crate::userdirs::config_dir().unwrap()));
}

// spec: CLIP-004
#[test]
fn clip_004_a_clip_is_stored_as_a_uuid_json_file_with_mode_0600_and_nothing_else_is_left() {
    let root = TestDir::new("clip-store");
    let dir = root.path().join("clips");
    let message = clip_json("");
    let file = store(&dir, message.as_bytes()).unwrap();
    assert_eq!(fs::read(&file).unwrap(), message.as_bytes());
    assert_eq!(file.parent(), Some(dir.as_path()));
    let name = file.file_name().unwrap().to_str().unwrap();
    let id = name.strip_suffix(".json").unwrap();
    let parts: Vec<&str> = id.split('-').collect();
    assert_eq!(parts.iter().map(|p| p.len()).collect::<Vec<_>>(), [8, 4, 4, 4, 12], "{id}");
    assert!(parts[2].starts_with('4') && "89ab".contains(&parts[3][..1]), "{id}");
    assert!(id.chars().all(|c| c == '-' || c.is_ascii_hexdigit()));
    // no temporary file stays, and a second clip has another name
    let other = store(&dir, message.as_bytes()).unwrap();
    assert_ne!(file, other);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        // CLIP-005: the folder is made with mode 0700
        assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
    }
}

// spec: CLIP-003
#[test]
fn clip_003_a_bad_message_writes_nothing_and_does_not_even_make_the_folder() {
    let root = TestDir::new("clip-bad");
    let dir = root.path().join("clips");
    assert!(matches!(store(&dir, b"nonsense"), Err(SpoolError::Rejected(Reject::NotJson))));
    assert!(!dir.exists());
    assert!(SpoolError::Rejected(Reject::NotJson).to_string().contains("JSON"));
}

// spec: CLIP-006
#[test]
fn clip_006_the_spool_holds_100_clips_and_the_101st_is_refused() {
    let root = TestDir::new("clip-full");
    let dir = root.path().join("clips");
    let message = clip_json("");
    for _ in 0..MAX_PENDING {
        store(&dir, message.as_bytes()).unwrap();
    }
    assert_eq!(store(&dir, message.as_bytes()), Err(SpoolError::Full));
    assert_eq!(SpoolError::Full.to_string(), "spool full");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), MAX_PENDING);
    // the quarantine folder and other files are not clips waiting; a taken clip frees a place
    let first = fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
    fs::remove_file(first).unwrap();
    fs::create_dir(dir.join("quarantine")).unwrap();
    fs::write(dir.join("note.txt"), "x").unwrap();
    store(&dir, message.as_bytes()).unwrap();
}

#[cfg(unix)]
mod unix {
    use super::*;
    use crate::clip::spool::{dir_problem, file_problem};
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn meta(p: &std::path::Path) -> fs::Metadata {
        fs::symlink_metadata(p).unwrap()
    }

    // spec: CLIP-005
    #[test]
    fn clip_005_the_host_refuses_a_spool_folder_that_is_a_symlink_or_writable_by_others() {
        let root = TestDir::new("clip-unsafe");
        let real = root.path().join("real");
        fs::create_dir(&real).unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o700)).unwrap();
        let link = root.path().join("clips");
        symlink(&real, &link).unwrap();
        assert!(matches!(store(&link, clip_json("").as_bytes()), Err(SpoolError::Unsafe(why)) if why.contains("symlink")));
        assert_eq!(fs::read_dir(&real).unwrap().count(), 0);

        for mode in [0o770, 0o707, 0o777, 0o720] {
            let dir = root.path().join(format!("m{mode:o}"));
            fs::create_dir(&dir).unwrap();
            fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).unwrap();
            assert!(matches!(store(&dir, clip_json("").as_bytes()), Err(SpoolError::Unsafe(why)) if why.contains("writable")), "{mode:o}");
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        }
        // a folder that is the person's own and closed to others is used as it is (not tightened, not refused)
        let ok = root.path().join("ok");
        fs::create_dir(&ok).unwrap();
        fs::set_permissions(&ok, fs::Permissions::from_mode(0o750)).unwrap();
        store(&ok, clip_json("").as_bytes()).unwrap();
        // a plain file in place of the folder
        let file = root.path().join("file");
        fs::write(&file, "x").unwrap();
        assert!(matches!(store(&file, clip_json("").as_bytes()), Err(SpoolError::Unsafe(why)) if why.contains("not a folder")));
        assert!(SpoolError::Unsafe("why").to_string().contains("why"));
        assert!(SpoolError::Io("disk".into()).to_string().contains("disk"));
    }

    // spec: CLIP-005
    #[test]
    fn clip_005_the_host_refuses_a_spool_folder_of_another_user() {
        let root = TestDir::new("clip-owner");
        let dir = root.path().join("clips");
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        let file = dir.join("a.json");
        fs::write(&file, clip_json("")).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        let mine = std::os::unix::fs::MetadataExt::uid(&meta(&dir));
        assert_eq!(dir_problem(&meta(&dir), mine), None);
        assert_eq!(dir_problem(&meta(&dir), mine + 1), Some("the folder is owned by another user"));
        assert_eq!(file_problem(&meta(&file), mine), None);
        assert_eq!(file_problem(&meta(&file), mine + 1), Some("the file is owned by another user"));
    }

    // spec: CLIP-011
    #[test]
    fn clip_011_a_hand_made_file_with_a_wrong_mode_or_shape_is_not_trusted() {
        let root = TestDir::new("clip-recheck");
        let dir = root.path().join("clips");
        let good = store(&dir, clip_json(r#","action":"dialog""#).as_bytes()).unwrap();
        assert_eq!(check_clip_file(&good).unwrap().action, Action::Dialog);

        fs::set_permissions(&good, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(check_clip_file(&good), Err(SpoolError::Unsafe(why)) if why.contains("accessible")));
        fs::set_permissions(&good, fs::Permissions::from_mode(0o660)).unwrap();
        assert!(matches!(check_clip_file(&good), Err(SpoolError::Unsafe(_))));

        let linked = dir.join("link.json");
        symlink(&good, &linked).unwrap();
        assert!(matches!(check_clip_file(&linked), Err(SpoolError::Unsafe(why)) if why.contains("plain file")));
        assert!(matches!(check_clip_file(&dir), Err(SpoolError::Unsafe(_))));
    }
}

// spec: CLIP-011
#[test]
fn clip_011_the_importer_checks_shape_size_and_the_cleaned_address_again() {
    let root = TestDir::new("clip-shape");
    let write = |name: &str, body: &[u8]| {
        let path = root.path().join(name);
        crate::fsutil::write_atomic_private(&path, body).unwrap();
        path
    };
    let ok = write("ok.json", clip_json("").replace("/a\"", "/a?token=1#x\"").as_bytes());
    assert_eq!(check_clip_file(&ok).unwrap().url, "https://example.org/a");
    assert_eq!(check_clip_file(&write("bad.json", b"{}")), Err(SpoolError::Rejected(Reject::Version)));
    assert_eq!(check_clip_file(&write("junk.json", b"\xff\xfe")), Err(SpoolError::Rejected(Reject::NotJson)));
    assert!(matches!(check_clip_file(&write("evil.json", clip_json(r#","action":"x""#).as_bytes())), Err(SpoolError::Rejected(Reject::Shape(_)))));
    assert!(matches!(check_clip_file(&root.path().join("missing.json")), Err(SpoolError::Io(_))));
    // over the cap: refused from the size, before any byte is read (a sparse file costs no disk)
    let big = write("big.json", b"x");
    fs::OpenOptions::new().write(true).open(&big).unwrap().set_len(MAX_MESSAGE as u64 + 1).unwrap();
    assert_eq!(check_clip_file(&big), Err(SpoolError::Rejected(Reject::TooLarge)));
}
