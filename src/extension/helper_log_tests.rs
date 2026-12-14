//! The helper's stderr log (#1360, EXT-286).

use super::helper_log::{path_in, pump, rotated, Log, FILE_CAP};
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
