use super::*;
use std::path::PathBuf;

fn parts<'a>(message: &'a str, facts: &'a str) -> Parts<'a> {
    Parts { version: "0.9.0", build: "abc123", started: 1_000, crashed: 1_050, place: "src/app.rs:10:5", view: "note", facts, message }
}

fn report(crashed: u64) -> Report {
    Report::new(&Parts { crashed, started: crashed - 30, ..parts("boom", r#"{"shale":"0.9.0"}"#) }, None)
}

// spec: CRASH-002
#[test]
fn crash_002_a_report_reads_back_as_it_was_written_with_the_facts_the_place_and_the_view() {
    let made = Report::new(&parts("index out of bounds: the len is 3 but the index is 7\nsecond line\twith a tab", r#"{"shale":"0.9.0","view":"note"}"#), None);
    assert_eq!((made.version.as_str(), made.build.as_str(), made.started, made.crashed), ("0.9.0", "abc123", 1_000, 1_050));
    assert_eq!((made.place.as_str(), made.view.as_str(), made.facts.as_str()), ("src/app.rs:10:5", "note", r#"{"shale":"0.9.0","view":"note"}"#));
    assert!(!made.message_cut);
    assert_eq!(Report::parse(&made.to_text()), Ok(made.clone()));
    assert_eq!(made.times(), Times { started: 1_000, crashed: 1_050 });
    // a view that is no plain word, and none, are made fit
    assert_eq!(Report::new(&Parts { view: "a note <b>x</b>", ..parts("m", "") }, None).view, "other");
    assert_eq!(Report::new(&Parts { view: "", ..parts("m", "") }, None).view, "none");
    // a line break in a one-line field cannot start another field
    assert_eq!(Report::new(&Parts { place: "a\nview: forged", ..parts("m", "") }, None).place, "a view: forged");
    // the person's home folder in the message is `~`
    let home = PathBuf::from("/home/ann").join("notes");
    let home = home.parent().unwrap();
    let with_path = Report::new(&parts(&format!("No such file: {}/Notes/x.md", home.display()), ""), Some(home));
    assert_eq!(with_path.message, "No such file: ~/Notes/x.md");
}

// spec: CRASH-002
#[test]
fn crash_002_a_long_message_is_cut_to_2000_characters_on_a_character_boundary_and_marked() {
    let long: String = "äöü€😀".chars().cycle().take(MAX_MESSAGE_CHARS + 500).collect();
    let made = Report::new(&parts(&long, ""), None);
    assert!(made.message_cut);
    assert_eq!(made.message.chars().count(), MAX_MESSAGE_CHARS);
    assert!(made.message.ends_with('…'));
    let back = Report::parse(&made.to_text()).expect("a cut message is a report");
    assert!(back.message_cut && back.message == made.message);
    // a message of exactly the limit is kept whole
    let exact: String = "x".repeat(MAX_MESSAGE_CHARS);
    let kept = Report::new(&parts(&exact, ""), None);
    assert!(!kept.message_cut && kept.message == exact);
    assert_eq!(cut_chars("abc", 3), ("abc".to_string(), false));
    assert_eq!(cut_chars("abcd", 3), ("ab…".to_string(), true));
}

// spec: CRASH-002
#[test]
fn crash_002_the_place_names_shales_source_and_no_folder_of_the_builder() {
    assert_eq!(clean_place("src/app.rs", 10, 5), "src/app.rs:10:5");
    assert_eq!(clean_place("crates/shale-fsio/src/lib.rs", 1, 2), "crates/shale-fsio/src/lib.rs:1:2");
    let registry = "/home/builder/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/winit-0.30.13/src/event_loop.rs";
    assert_eq!(clean_place(registry, 7, 8), "winit-0.30.13/src/event_loop.rs:7:8");
    assert_eq!(clean_place("/rustc/0123abcd/library/core/src/option.rs", 9, 1), "library/core/src/option.rs:9:1");
    // a path of Windows, and any other absolute path: the last two parts only
    assert_eq!(clean_place(r"C:\Users\builder\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\egui-0.34.1\src\ui.rs", 3, 4), "egui-0.34.1/src/ui.rs:3:4");
    for place in [clean_place("/home/builder/work/shale/src/app.rs", 1, 1), clean_place(r"C:\Users\builder\work\shale\src\app.rs", 1, 1)] {
        assert_eq!(place, "src/app.rs:1:1");
        assert!(!place.contains("builder"));
    }
}

// spec: CRASH-003
#[test]
fn crash_003_a_report_is_written_for_the_user_only_and_the_ten_newest_are_kept() {
    let tmp = test_dir::TestDir::new("crash-keep");
    let dir = tmp.join("crashes");
    let mut first = None;
    for t in 100..112u64 {
        let path = write(&dir, &report(t)).expect("a report is written");
        first.get_or_insert(path);
    }
    let kept = list(&dir);
    assert_eq!(kept.len(), KEEP, "the {KEEP} newest are kept");
    assert!(!first.unwrap().exists(), "the oldest is gone");
    assert!(kept[0].ends_with(report_file_name(102)) && kept[KEEP - 1].ends_with(report_file_name(111)), "{kept:?}");
    // what was written is the report
    assert_eq!(load(&dir, &kept[KEEP - 1]), Ok(report(111)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&kept[0]), 0o600, "the file is for the user only");
        assert_eq!(mode(&dir), 0o700, "so is the folder");
    }
    // a mark goes with its report
    mark_unseen(&kept[0]).unwrap();
    assert_eq!(unseen(&dir), vec![kept[0].clone()]);
    write(&dir, &report(112)).unwrap();
    assert!(unseen(&dir).is_empty(), "the mark of a report that is gone is gone too");
}

fn report_file_name(crashed: u64) -> String {
    format!("crash-{crashed:012}-1.txt")
}

// spec: CRASH-003
#[test]
fn crash_003_reports_of_one_second_get_numbered_names_and_none_is_replaced() {
    let tmp = test_dir::TestDir::new("crash-same-second");
    let dir = tmp.join("crashes");
    let a = write(&dir, &Report { message: "first".into(), ..report(500) }).unwrap();
    let b = write(&dir, &Report { message: "second".into(), ..report(500) }).unwrap();
    assert_ne!(a, b);
    assert_eq!(load(&dir, &a).unwrap().message, "first");
    assert_eq!(load(&dir, &b).unwrap().message, "second");
    assert_eq!(list(&dir), vec![a, b]);
}

// spec: CRASH-004
#[test]
fn crash_004_a_report_has_a_field_for_the_listed_facts_only_and_the_message_is_a_part_of_its_own() {
    let secret = "TEXT OF A NOTE: the password of the bank is hunter2";
    let made = Report::new(&parts(secret, r#"{"shale":"0.9.0"}"#), None);
    let text = made.to_text();
    let (head, message) = text.split_once(&format!("\n{MESSAGE_MARK}\n")).expect("the message has a part of its own");
    assert_eq!(message, format!("{secret}\n"));
    assert!(!head.contains("hunter2"), "the message is nowhere but in its part");
    let keys: Vec<&str> = head.lines().skip(1).filter_map(|l| l.split_once(": ").map(|(k, _)| k)).collect();
    assert_eq!(keys, ["format", "version", "build", "started", "crashed", "place", "view", "facts", "message cut"], "a field for each fact that may be in a report and for nothing else");
    // the copy without the message holds none of it, and says so
    let copy = made.render(false);
    assert!(!copy.contains("hunter2") && !copy.contains(MESSAGE_MARK));
    assert!(copy.contains("left out of this copy"));
    assert!(copy.contains(r#"facts: {"shale":"0.9.0"}"#) && copy.contains("place: src/app.rs:10:5"));
}

// spec: CRASH-005
#[test]
fn crash_005_a_report_file_is_read_only_when_it_is_small_plain_text_in_the_folder_of_reports() {
    let tmp = test_dir::TestDir::new("crash-load");
    let dir = tmp.join("crashes");
    let good = write(&dir, &report(900)).unwrap();
    assert_eq!(load(&dir, &good), Ok(report(900)));
    let put = |name: &str, text: &str| {
        let path = dir.join(name);
        crate::fsutil::write_atomic(&path, text.as_bytes()).unwrap();
        path
    };
    let text = report(901).to_text();
    // too big
    let big = put(&report_file_name(902), &format!("{text}{}", "x".repeat(MAX_FILE_BYTES)));
    assert!(load(&dir, &big).is_err());
    // a name that is no report's
    assert!(load(&dir, &put("notes.txt", &text)).unwrap_err().contains("not in the folder"));
    // outside the folder
    let other = tmp.join("other");
    std::fs::create_dir_all(&other).unwrap();
    let outside = other.join(report_file_name(903));
    crate::fsutil::write_atomic(&outside, text.as_bytes()).unwrap();
    assert!(load(&dir, &outside).unwrap_err().contains("not in the folder"));
    // not plain text, not the format, a field that is no number, no message part
    assert!(load(&dir, &put(&report_file_name(904), &text.replace("view: note", "view: no\u{1b}te"))).unwrap_err().contains("plain text"));
    assert!(load(&dir, &put(&report_file_name(905), "just some text\n")).is_err());
    assert!(load(&dir, &put(&report_file_name(906), &text.replace("crashed: 901", "crashed: soon"))).unwrap_err().contains("not a number"));
    assert!(load(&dir, &put(&report_file_name(907), &text.replace(MESSAGE_MARK, "--- something else ---"))).unwrap_err().contains("message is missing"));
    assert!(load(&dir, &put(&report_file_name(908), &text.replace("format: 1", "format: 9"))).unwrap_err().contains("format"));
    let too_long = text.replacen("boom", &"y".repeat(MAX_MESSAGE_CHARS + 1), 1);
    assert!(load(&dir, &put(&report_file_name(909), &too_long)).unwrap_err().contains("longer"));
    // a link is no report, even to a good one
    #[cfg(unix)]
    {
        let link = dir.join(report_file_name(910));
        std::os::unix::fs::symlink(&good, &link).unwrap();
        assert!(load(&dir, &link).unwrap_err().contains("plain file"));
        assert!(!list(&dir).contains(&link), "a link is not listed");
    }
    assert!(load(&dir, &dir.join(report_file_name(999))).is_err(), "a file that is not there");
}

// spec: CRASH-008
#[test]
fn crash_008_a_crash_soon_after_a_start_that_follows_another_one_is_a_repeat() {
    let t = |started, crashed| Times { started, crashed };
    let first = t(1_000, 1_060);
    // the restart came 20 s after the first crash and crashed 90 s after its own start
    assert!(repeats(Some(first), t(1_080, 1_170)));
    // exactly at the limits
    assert!(repeats(Some(t(1_000, 1_120)), t(1_120 + RESTART_GAP_SECS, 1_120 + RESTART_GAP_SECS + QUICK_SECS)));
    // no crash before it
    assert!(!repeats(None, t(1_080, 1_170)));
    // the second one lasted longer than 2 minutes after its start
    assert!(!repeats(Some(first), t(1_080, 1_080 + QUICK_SECS + 1)));
    // the first one did
    assert!(!repeats(Some(t(1_000, 1_000 + QUICK_SECS + 1)), t(1_200, 1_230)));
    // the restart came long after the first crash
    assert!(!repeats(Some(first), t(1_060 + RESTART_GAP_SECS + 1, 1_060 + RESTART_GAP_SECS + 30)));
    // a run that started before the earlier one crashed is not its restart
    assert!(!repeats(Some(first), t(1_030, 1_050)));
    // a clock that went back makes no repeat and no panic
    assert!(!repeats(Some(first), t(2_000, 1_900)));
}

// spec: CRASH-006
#[test]
fn crash_006_a_report_that_was_not_shown_is_listed_until_it_is_dismissed() {
    let tmp = test_dir::TestDir::new("crash-unseen");
    let dir = tmp.join("crashes");
    let (a, b) = (write(&dir, &report(300)).unwrap(), write(&dir, &report(400)).unwrap());
    assert!(unseen(&dir).is_empty(), "a report that was shown has no mark");
    mark_unseen(&b).unwrap();
    mark_unseen(&b).expect("a mark that is there is fine");
    assert_eq!(unseen(&dir), vec![b.clone()]);
    dismiss(&b);
    assert!(unseen(&dir).is_empty());
    assert!(a.exists() && b.exists(), "dismissing keeps the report");
    // the report before it, for the rule of a repeat
    assert_eq!(previous_times(&dir, &b), Some(report(300).times()));
    assert_eq!(previous_times(&dir, &a), None);
    assert!(is_inside(&dir, &dir) && !is_inside(&dir, &tmp.join("elsewhere")));
}

// spec: CRASH-008
#[test]
fn crash_008_a_tab_copy_is_a_new_file_that_is_never_replaced() {
    let tmp = test_dir::TestDir::new("crash-tab-copy");
    let dir = tmp.join("tab-copies");
    let a = save_tab_copy(&dir, b"{\"tabs\":[1]}", 77).unwrap();
    let b = save_tab_copy(&dir, b"{\"tabs\":[2]}", 77).unwrap();
    assert_ne!(a, b);
    assert_eq!(crate::fsutil::read_to_string(&a).unwrap(), "{\"tabs\":[1]}");
    assert_eq!(crate::fsutil::read_to_string(&b).unwrap(), "{\"tabs\":[2]}");
}

// spec: CRASH-006
#[test]
fn crash_006_a_crash_report_is_written_with_its_mark_and_a_second_one_of_the_same_second_gets_its_own() {
    let tmp = test_dir::TestDir::new("crash-write-unseen");
    let dir = tmp.join("crashes");
    let a = write_unseen(&dir, &report(700)).unwrap();
    let b = write_unseen(&dir, &report(700)).unwrap();
    assert_ne!(a, b);
    assert_eq!(unseen(&dir), vec![a.clone(), b.clone()], "each report has its mark");
    assert_eq!(load(&dir, &a), Ok(report(700)));
    dismiss(&a);
    assert_eq!(unseen(&dir), vec![b]);
    // a report that is pruned takes its mark along
    for t in 701..720u64 {
        write_unseen(&dir, &report(t)).unwrap();
    }
    assert_eq!(list(&dir).len(), KEEP);
    assert!(unseen(&dir).len() <= KEEP);
    assert!(std::fs::read_dir(&dir).unwrap().flatten().all(|e| e.file_name().to_string_lossy().ends_with(".txt") || unseen(&dir).iter().any(|p| p.with_extension("unseen") == e.path())), "no mark without its report");
}
