//! The helper's stderr log (#1360, EXT-286).

use super::helper_log::{log_dir, path_in, pump, rotated, Log, FILE_CAP};
use super::launch::{work_dir, ProcessLauncher};
use std::io::Cursor;

// spec: EXT-286
#[test]
fn ext_286_the_stderr_of_a_helper_is_written_line_by_line_with_its_secrets_scrubbed() {
    let dir = test_dir::TestDir::new("ext-helper-log");
    let text = "starting\nGET https://hs.example.org/sync?access_token=syt_secret failed\nAuthorization: Bearer abc.def\nlast line without a break";
    pump(Cursor::new(text.as_bytes().to_vec()), Log::new(path_in(&dir)));
    let written = std::fs::read_to_string(path_in(&dir)).unwrap();
    assert_eq!(written, "starting\nGET https://hs.example.org/sync?[hidden] failed\nAuthorization: [hidden]\nlast line without a break\n");
    assert!(!written.contains("secret") && !written.contains("abc.def"));
}

// spec: EXT-286
#[test]
fn ext_286_a_silent_helper_leaves_no_file_and_a_second_start_appends() {
    let dir = test_dir::TestDir::new("ext-helper-log-append");
    pump(Cursor::new(Vec::new()), Log::new(path_in(&dir)));
    assert!(!path_in(&dir).exists());
    pump(Cursor::new(b"first\n".to_vec()), Log::new(path_in(&dir)));
    pump(Cursor::new(b"second\n".to_vec()), Log::new(path_in(&dir)));
    assert_eq!(std::fs::read_to_string(path_in(&dir)).unwrap(), "first\nsecond\n");
}

// spec: EXT-286
#[test]
fn ext_286_the_log_is_capped_at_two_files_and_keeps_the_newest_lines() {
    let dir = test_dir::TestDir::new("ext-helper-log-cap");
    let line = format!("{}\n", "x".repeat(1023));
    let lines = (FILE_CAP as usize / line.len()) * 5 / 2;
    let mut text: String = line.repeat(lines);
    text.push_str("the very last line\n");
    pump(Cursor::new(text.into_bytes()), Log::new(path_in(&dir)));
    let (now, old) = (std::fs::metadata(path_in(&dir)).unwrap().len(), std::fs::metadata(rotated(&path_in(&dir))).unwrap().len());
    assert!(now <= FILE_CAP && old <= FILE_CAP, "{now} and {old} bytes");
    assert!(std::fs::read_to_string(path_in(&dir)).unwrap().ends_with("the very last line\n"));
    // 2.5 caps were written; the oldest half cap is gone
    assert!(now + old < (FILE_CAP as usize / line.len() * 5 / 2 * line.len()) as u64);
}

// spec: EXT-286
#[test]
fn ext_286_a_line_longer_than_the_limit_is_cut_into_pieces_and_none_is_lost() {
    let dir = test_dir::TestDir::new("ext-helper-log-long");
    let text = format!("{}\nnext\n", "y".repeat(150_000));
    pump(Cursor::new(text.into_bytes()), Log::new(path_in(&dir)));
    let written = std::fs::read_to_string(path_in(&dir)).unwrap();
    assert_eq!(written.matches('y').count(), 150_000);
    assert!(written.ends_with("next\n"));
}

// spec: EXT-286
#[test]
fn ext_286_the_log_is_in_no_folder_that_the_policy_of_the_helper_reads_or_writes() {
    let dir = test_dir::TestDir::new("ext-helper-log-policy");
    let launcher = ProcessLauncher::new("mail", dir.join("bin").join("shale-source-mail"), dir.to_path_buf()).unwrap();
    let policy = launcher.policy(&work_dir(dir.as_ref(), "mail"));
    let log = path_in(&log_dir(dir.as_ref(), "mail"));
    assert!(log.starts_with(dir.join("shale").join("addon-logs")));
    assert!(!log.starts_with(work_dir(dir.as_ref(), "mail")), "not in the folder the helper writes");
    for folder in policy.read.iter().chain(policy.write.iter()).chain(policy.kept.iter()) {
        assert!(!log.starts_with(folder) && !folder.starts_with(log_dir(dir.as_ref(), "mail")), "{} holds or is in the log folder", folder.display());
    }
}

// spec: EXT-286
#[test]
fn ext_286_the_folder_of_the_log_is_made_private_by_the_start_and_an_old_log_in_the_data_folder_is_left_alone() {
    let dir = test_dir::TestDir::new("ext-helper-log-keep");
    let old = path_in(&work_dir(dir.as_ref(), "mail"));
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, "from an earlier build\n").unwrap();
    super::helper_log::keep(Cursor::new(b"line\n".to_vec()), dir.as_ref(), "mail");
    let log = path_in(&log_dir(dir.as_ref(), "mail"));
    // the thread is on its own: wait for its line
    let mut tries = 0;
    while !std::fs::read_to_string(&log).is_ok_and(|t| t == "line\n") {
        tries += 1;
        assert!(tries < 5_000_000, "the line is written");
        std::thread::yield_now();
    }
    assert_eq!(std::fs::read_to_string(&old).unwrap(), "from an earlier build\n", "the old file is not read, moved or written");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(log.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
    }
}

// spec: EXT-286
// A symbolic link needs a privilege on Windows that a test machine may not give, so the link tests run where a link is made without one.
#[cfg(unix)]
#[test]
fn ext_286_a_link_at_the_log_is_not_followed_and_its_target_is_unchanged() {
    let dir = test_dir::TestDir::new("ext-helper-log-link");
    let target = dir.join("target.txt");
    std::fs::write(&target, "precious\n").unwrap();
    std::os::unix::fs::symlink(&target, path_in(&dir)).unwrap();
    pump(Cursor::new(b"one\ntwo\n".to_vec()), Log::new(path_in(&dir)));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "precious\n");
    assert!(std::fs::symlink_metadata(path_in(&dir)).unwrap().file_type().is_symlink(), "the link is left as it is");
}

// spec: EXT-286
#[cfg(unix)]
#[test]
fn ext_286_a_link_as_the_folder_of_the_log_is_not_followed() {
    let dir = test_dir::TestDir::new("ext-helper-log-folder-link");
    let real = dir.join("real");
    std::fs::create_dir_all(&real).unwrap();
    let folder = dir.join("logs");
    std::os::unix::fs::symlink(&real, &folder).unwrap();
    pump(Cursor::new(b"one\n".to_vec()), Log::new(path_in(&folder)));
    assert_eq!(std::fs::read_dir(&real).unwrap().count(), 0, "nothing is written below the target of the link");
}

// spec: EXT-286
#[cfg(unix)]
#[test]
fn ext_286_a_link_at_the_older_log_is_replaced_by_the_rotation_and_its_target_is_unchanged() {
    let dir = test_dir::TestDir::new("ext-helper-log-link-old");
    let target = dir.join("target.txt");
    std::fs::write(&target, "precious\n").unwrap();
    std::fs::write(path_in(&dir), "a".repeat(FILE_CAP as usize - 3)).unwrap();
    std::os::unix::fs::symlink(&target, rotated(&path_in(&dir))).unwrap();
    pump(Cursor::new(b"over the cap\n".to_vec()), Log::new(path_in(&dir)));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "precious\n");
    let old = std::fs::symlink_metadata(rotated(&path_in(&dir))).unwrap();
    assert!(old.is_file() && old.len() == FILE_CAP - 3, "the link itself was replaced by the older log");
    assert_eq!(std::fs::read_to_string(path_in(&dir)).unwrap(), "over the cap\n");
}

// spec: EXT-286
#[test]
fn ext_286_a_rotation_that_fails_stops_the_log_so_that_it_never_grows_over_the_cap() {
    let dir = test_dir::TestDir::new("ext-helper-log-stuck");
    let size = FILE_CAP as usize - 3;
    std::fs::write(path_in(&dir), "a".repeat(size)).unwrap();
    // a folder with something in it at the place of the older log: no rename can replace it
    let old = rotated(&path_in(&dir));
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("keep"), "x").unwrap();
    pump(Cursor::new(b"line one\nline two\nline three\n".to_vec()), Log::new(path_in(&dir)));
    assert_eq!(std::fs::metadata(path_in(&dir)).unwrap().len(), size as u64, "nothing was appended over the cap");
    assert!(old.is_dir() && old.join("keep").exists());
}
